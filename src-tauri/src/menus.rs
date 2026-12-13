use crate::browser::{self, AppState, PageContextMenuData};
use crate::omnibox;
use crate::shield::extract_host;
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder,
    WindowEvent,
};

fn truncate_preview(s: &str, max_chars: usize) -> String {
    let clean: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = clean.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}...", head)
    } else {
        head
    }
}

fn format_bytes(b: u64) -> String {
    if b < 1024 {
        format!("{} B", b)
    } else if b < 1024 * 1024 {
        format!("{:.1} KB", b as f64 / 1024.0)
    } else if b < 1024 * 1024 * 1024 {
        format!("{:.1} MB", b as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", b as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

fn group_color_hex(color: &str) -> &'static str {
    match color {
        "red" => "#ef4444",
        "yellow" => "#eab308",
        "green" => "#22c55e",
        "pink" => "#ec4899",
        "purple" => "#a855f7",
        "cyan" => "#06b6d4",
        "orange" => "#f97316",
        _ => "#3b82f6",
    }
}

fn extension_icon_src(id: &str, name: &str, icon: &str, enabled: bool) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    if id == "ext-adblock-ddkjiahe" || lower.contains("ublock origin lite") {
        return Some(
            if enabled {
                "assets/icons/ubol-on.png"
            } else {
                "assets/icons/ubol-off.png"
            }
            .into(),
        );
    }
    if id.starts_with("ext-adblock-") || lower.contains("ublock") {
        return Some(
            if enabled {
                "assets/icons/ubo-on.png"
            } else {
                "assets/icons/ubo-off.png"
            }
            .into(),
        );
    }
    if id == "builtin-dark-reader" || lower.contains("dark reader") {
        return Some("assets/icons/darkreader.png".into());
    }
    if icon.starts_with("data:image/") || icon.starts_with("assets/") {
        return Some(icon.to_string());
    }
    None
}

fn theme_meta(state: &Arc<AppState>) -> (String, String) {
    let cfg = state.settings.read().map(|g| g.clone()).unwrap_or_default();
    (cfg.theme, cfg.accent_color)
}

pub fn prewarm_floating_menu(app: &AppHandle, state: &Arc<AppState>) {
    let _ = ensure_menu_window(app, state);
}

fn ensure_menu_window(
    app: &AppHandle,
    state: &Arc<AppState>,
) -> Result<tauri::WebviewWindow, String> {
    if let Some(existing) = app.get_webview_window("velo-menu") {
        return Ok(existing);
    }
    let win = WebviewWindowBuilder::new(
        app,
        "velo-menu",
        WebviewUrl::App("menu-popup.html".into()),
    )
    .title("Velo Menu")
    .inner_size(276.0, 320.0)
    .decorations(false)
    .resizable(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .shadow(true)
    .visible(false)
    .build()
    .map_err(|e| format!("Failed to create floating menu: {}", e))?;

    let win_clone = win.clone();
    let app_blur = app.clone();
    let state_blur = state.clone();
    win.on_window_event(move |ev| {
        if let WindowEvent::Focused(false) = ev {
            if win_clone.is_visible().unwrap_or(false) {
                let _ = win_clone.hide();
                let key = state_blur
                    .active_native_menu
                    .write()
                    .ok()
                    .and_then(|mut g| g.take())
                    .unwrap_or_else(|| "velo-menu".into());
                if key == "downloads" {
                    let _ = app_blur.emit_to("chrome", "downloads:seen", true);
                }
                if let Ok(mut last) = state_blur.last_menu_closed.write() {
                    *last = Some((key, std::time::Instant::now()));
                }
            }
        }
    });
    Ok(win)
}

pub fn close_floating_menu(app: &AppHandle, state: &Arc<AppState>) {
    if let Some(win) = app.get_webview_window("velo-menu") {
        if win.is_visible().unwrap_or(false) {
            let _ = win.hide();
        }
    }
    let prev = state
        .active_native_menu
        .write()
        .ok()
        .and_then(|mut g| g.take());
    if let Some(k) = prev {
        if k == "downloads" {
            let _ = app.emit_to("chrome", "downloads:seen", true);
        }
        if let Ok(mut last) = state.last_menu_closed.write() {
            *last = Some((k, std::time::Instant::now()));
        }
    }
}

fn should_toggle_close(app: &AppHandle, state: &Arc<AppState>, menu_key: &str) -> bool {
    if let Some(win) = app.get_webview_window("velo-menu") {
        if win.is_visible().unwrap_or(false) {
            let cur = state.active_native_menu.read().ok().and_then(|g| g.clone());
            if cur.as_deref() == Some(menu_key) {
                close_floating_menu(app, state);
                return true;
            }
        }
    }
    if let Ok(mut last) = state.last_menu_closed.write() {
        if let Some((ref prev_key, ts)) = *last {
            if prev_key == menu_key && ts.elapsed() < std::time::Duration::from_millis(360) {
                *last = None;
                return true;
            }
        }
    }
    false
}

fn compute_menu_physical_pos(
    main_win: &tauri::Window,
    anchor_x: f64,
    anchor_y: f64,
    align_right: bool,
    w_log: f64,
    h_log: f64,
) -> PhysicalPosition<i32> {
    let scale = main_win.scale_factor().unwrap_or(1.0);
    let inner_pos = main_win
        .inner_position()
        .unwrap_or(PhysicalPosition::new(100, 100));
    let inner_size = main_win
        .inner_size()
        .unwrap_or(tauri::PhysicalSize::new(1280, 800));

    let pad = (8.0 * scale).round() as i32;
    let w_phys = (w_log * scale).round() as i32;
    let h_phys = (h_log * scale).round() as i32;

    let min_x = inner_pos.x + pad;
    let max_x = (inner_pos.x + inner_size.width as i32 - w_phys - pad).max(min_x);
    let desired_x = if align_right {
        inner_pos.x + (anchor_x * scale).round() as i32 - w_phys
    } else {
        inner_pos.x + (anchor_x * scale).round() as i32
    };
    let px = desired_x.clamp(min_x, max_x);

    let min_y = inner_pos.y + pad;
    let max_y = (inner_pos.y + inner_size.height as i32 - h_phys - pad).max(min_y);
    let desired_y = inner_pos.y + (anchor_y * scale).round() as i32;
    let py = if desired_y + h_phys > inner_pos.y + inner_size.height as i32 - pad {
        (desired_y - h_phys - (6.0 * scale).round() as i32).clamp(min_y, max_y)
    } else {
        desired_y.clamp(min_y, max_y)
    };

    PhysicalPosition::new(px, py)
}

fn open_floating_menu(
    app: &AppHandle,
    state: &Arc<AppState>,
    menu_key: &str,
    anchor_x: f64,
    anchor_y: f64,
    align_right: bool,
    width: f64,
    items: Vec<Value>,
) -> Result<(), String> {
    open_floating_menu_opts(app, state, menu_key, anchor_x, anchor_y, align_right, width, items, false)
}

fn open_floating_menu_opts(
    app: &AppHandle,
    state: &Arc<AppState>,
    menu_key: &str,
    anchor_x: f64,
    anchor_y: f64,
    align_right: bool,
    width: f64,
    items: Vec<Value>,
    force_open: bool,
) -> Result<(), String> {
    if !force_open && should_toggle_close(app, state, menu_key) {
        return Ok(());
    }
    browser::close_ublock_popup(app, state);

    let Some(main_win) = app.get_window("main") else {
        return Err("Main window not found".into());
    };
    let (theme, accent_color) = theme_meta(state);
    let payload = json!({
        "menuKey": menu_key,
        "width": width,
        "theme": theme,
        "accentColor": accent_color,
        "items": items,
    });

    if let Ok(mut p) = state.current_menu_payload.write() {
        *p = payload.clone();
    }
    if let Ok(mut a) = state.current_menu_anchor.write() {
        *a = (anchor_x, anchor_y, align_right);
    }
    if let Ok(mut active) = state.active_native_menu.write() {
        *active = Some(menu_key.to_string());
    }

    let menu_win = ensure_menu_window(app, state)?;
    let est_h: f64 = items
        .iter()
        .map(|it| match it.get("kind").and_then(|v| v.as_str()).unwrap_or("item") {
            "sep" => 9.0,
            "section" => 24.0,
            "profileHeader" => 62.0,
            "header" => 52.0,
            "downloadActive" => 56.0,
            "pillBar" => 40.0,
            "zoom" => 36.0,
            "empty" => 42.0,
            _ => 33.0,
        })
        .sum::<f64>()
        + 14.0;
    let est_h = est_h.clamp(64.0, 620.0);
    let already_visible = menu_win.is_visible().unwrap_or(false);

    if already_visible {
        let _ = app.emit_to("velo-menu", "menu:render", &payload);
        let _ = menu_win.set_focus();
    } else {
        // Pre-size closely while STILL HIDDEN, emit menu:render, and let resize_floating_menu
        // apply exact measured pixel height + show() atomically (zero big-then-shrink flicker!)
        let pos = compute_menu_physical_pos(&main_win, anchor_x, anchor_y, align_right, width, est_h);
        let _ = menu_win.set_size(LogicalSize::new(width, est_h));
        let _ = menu_win.set_position(pos);
        let _ = app.emit_to("velo-menu", "menu:render", &payload);

        let app_fb = app.clone();
        let state_fb = state.clone();
        let key_fb = menu_key.to_string();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(180));
            let still_same = state_fb
                .active_native_menu
                .read()
                .ok()
                .and_then(|g| g.clone())
                .as_deref()
                == Some(key_fb.as_str());
            if still_same {
                if let Some(mw) = app_fb.get_webview_window("velo-menu") {
                    if !mw.is_visible().unwrap_or(false) {
                        let _ = mw.show();
                        let _ = mw.set_focus();
                    }
                }
            }
        });
    }
    Ok(())
}

pub fn resize_floating_menu(
    app: &AppHandle,
    state: &Arc<AppState>,
    width: f64,
    height: f64,
) -> Result<(), String> {
    let Some(menu_win) = app.get_webview_window("velo-menu") else {
        return Ok(());
    };
    let Some(main_win) = app.get_window("main") else {
        return Ok(());
    };
    let has_active_menu = state
        .active_native_menu
        .read()
        .ok()
        .map(|g| g.is_some())
        .unwrap_or(false);
    if !has_active_menu {
        return Ok(());
    }
    let (ax, ay, align_right) = state
        .current_menu_anchor
        .read()
        .map(|g| *g)
        .unwrap_or((100.0, 80.0, true));
    let w = width.clamp(210.0, 380.0);
    let h = height.clamp(48.0, 620.0);
    let pos = compute_menu_physical_pos(&main_win, ax, ay, align_right, w, h);
    let _ = menu_win.set_size(LogicalSize::new(w, h));
    let _ = menu_win.set_position(pos);
    if !menu_win.is_visible().unwrap_or(false) {
        let _ = menu_win.show();
        let _ = menu_win.set_focus();
    }
    Ok(())
}

fn build_chrome_menu_items(state: &Arc<AppState>) -> Vec<Value> {
    let snap = state.snapshot();
    let active_tab = snap
        .active_tab_id
        .as_deref()
        .and_then(|aid| snap.tabs.iter().find(|t| t.id == aid));
    let zoom_pct = active_tab
        .map(|t| (t.zoom * 100.0).round() as i32)
        .unwrap_or(100);
    let has_active_web = active_tab
        .map(|t| !omnibox::is_internal_url(&t.url))
        .unwrap_or(false);

    let reopen_label = if snap.closed_tabs_count > 0 {
        format!("Reopen Closed Tab ({})", snap.closed_tabs_count)
    } else {
        "Reopen Closed Tab".into()
    };

    vec![
        json!({ "kind": "item", "id": "menu:newtab", "icon": "add", "label": "New Tab", "kbd": "Ctrl+T" }),
        json!({ "kind": "item", "id": "menu:incognito", "icon": "visibility_off", "label": "New Incognito Tab", "kbd": "Ctrl+Shift+N" }),
        json!({ "kind": "item", "id": "menu:reopen", "icon": "undo", "label": reopen_label, "kbd": "Ctrl+Shift+T", "disabled": snap.closed_tabs_count == 0 }),
        json!({ "kind": "sep" }),
        json!({ "kind": "zoom", "zoomPct": zoom_pct, "disabled": !has_active_web }),
        json!({ "kind": "sep" }),
        json!({ "kind": "item", "id": "menu:gemini", "icon": "gemini", "label": "Gemini Side Panel", "kbd": "Ctrl+Shift+G" }),
        json!({ "kind": "item", "id": "menu:flow", "icon": "sync", "label": "Velo Flow Sync", "kbd": "Ctrl+Shift+F" }),
        json!({ "kind": "sep" }),
        json!({ "kind": "item", "id": "menu:history", "icon": "history", "label": "History", "kbd": "Ctrl+H" }),
        json!({ "kind": "item", "id": "menu:bookmarks", "icon": "bookmark", "label": "Bookmarks", "kbd": "Ctrl+Shift+O" }),
        json!({ "kind": "item", "id": "menu:downloads", "icon": "download", "label": "Downloads", "kbd": "Ctrl+J" }),
        json!({ "kind": "item", "id": "menu:passwords", "icon": "key", "label": "Passwords & Autofill" }),
        json!({ "kind": "item", "id": "menu:extensions", "icon": "extension", "label": "Extensions" }),
        json!({ "kind": "sep" }),
        json!({ "kind": "item", "id": "menu:find", "icon": "search", "label": "Find in Page", "kbd": "Ctrl+F" }),
        json!({ "kind": "item", "id": "menu:print", "icon": "print", "label": "Print...", "kbd": "Ctrl+P", "disabled": !has_active_web }),
        json!({ "kind": "item", "id": "menu:devtools", "icon": "code", "label": "Developer Tools", "kbd": "F12" }),
        json!({ "kind": "item", "id": "menu:sleep_all", "icon": "bedtime", "label": "Sleep Background Tabs" }),
        json!({ "kind": "sep" }),
        json!({ "kind": "item", "id": "menu:settings", "icon": "settings", "label": "Settings", "kbd": "Ctrl+," }),
    ]
}

fn build_shield_menu_items(state: &Arc<AppState>) -> Vec<Value> {
    let cfg = state.settings.read().map(|g| g.clone()).unwrap_or_default();
    let snap = state.snapshot();
    let active_tab = snap
        .active_tab_id
        .as_deref()
        .and_then(|aid| snap.tabs.iter().find(|t| t.id == aid));
    let host = active_tab
        .filter(|t| !omnibox::is_internal_url(&t.url))
        .and_then(|t| extract_host(&t.url));
    let tab_blocked = active_tab.map(|t| t.blocked_count).unwrap_or(0);
    let total_rules = state
        .shield
        .read()
        .map(|sh| sh.total_rules_count())
        .unwrap_or(0);

    let mut items = vec![
        json!({
            "kind": "header",
            "icon": "shield",
            "title": "Velo Shield",
            "subtitle": format!("{} filter rules active", total_rules),
            "badge": if cfg.shield_enabled { "Active" } else { "Paused" },
            "badgeTone": if cfg.shield_enabled { "success" } else { "warn" }
        }),
        json!({
            "kind": "stats",
            "leftNum": tab_blocked,
            "leftLabel": "Blocked on tab",
            "rightNum": snap.total_blocked,
            "rightLabel": "Session total"
        }),
        json!({
            "kind": "toggle",
            "id": "shield:toggle_master",
            "icon": "power_settings_new",
            "label": "Built-in Ad & Tracker Shield",
            "sub": "Independent of extensions",
            "checked": cfg.shield_enabled
        }),
    ];

    if let Some(ref h) = host {
        let is_wl = state
            .shield
            .read()
            .map(|sh| sh.is_whitelisted(h))
            .unwrap_or(false);
        items.push(json!({ "kind": "sep" }));
        items.push(json!({
            "kind": "item",
            "id": "shield:toggle_site",
            "icon": if is_wl { "shield" } else { "warning" },
            "label": if is_wl { format!("Resume Shield on {}", h) } else { format!("Pause Shield on {}", h) }
        }));
    }

    items.push(json!({ "kind": "sep" }));
    items.push(json!({ "kind": "item", "id": "shield:update_lists", "icon": "sync", "label": "Update Filter Lists Now" }));
    items.push(json!({ "kind": "item", "id": "shield:settings", "icon": "settings", "label": "Privacy & Shield Settings" }));
    items
}

fn build_extensions_menu_items(state: &Arc<AppState>) -> Vec<Value> {
    let scripts = state
        .userscripts_cache
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();

    let mut items = vec![json!({
        "kind": "header",
        "icon": "extension",
        "title": "Extensions",
        "subtitle": format!("{} installed", scripts.len()),
        "badge": "Toolbar",
        "badgeTone": "accent"
    })];

    if scripts.is_empty() {
        items.push(json!({ "kind": "empty", "label": "No extensions installed yet" }));
    } else {
        items.push(json!({ "kind": "sep" }));
        for sc in scripts.iter().take(16) {
            let lower = sc.name.to_ascii_lowercase();
            let is_adblock = sc.id.starts_with("ext-adblock-")
                || lower.contains("ublock")
                || lower.contains("adblock");
            let img = extension_icon_src(&sc.id, &sc.name, &sc.icon, sc.enabled);
            items.push(json!({
                "kind": "toggle",
                "id": format!("ext:toggle:{}", sc.id),
                "rowId": if is_adblock { format!("ext:open_ublock:{}", sc.id) } else { String::new() },
                "icon": if img.is_none() { "extension" } else { "" },
                "img": img,
                "label": truncate_preview(&sc.name, 28),
                "sub": if is_adblock { "Click to open controls" } else if sc.enabled { "Active" } else { "Paused" },
                "checked": sc.enabled
            }));
        }
    }

    items.push(json!({ "kind": "sep" }));
    items.push(json!({ "kind": "item", "id": "ext:manage", "icon": "settings", "label": "Manage Extensions" }));
    items.push(json!({ "kind": "item", "id": "ext:webstore", "icon": "storefront", "label": "Browse Chrome Web Store" }));
    items
}

pub fn show_chrome_menu(
    app: &AppHandle,
    state: &Arc<AppState>,
    x: f64,
    y: f64,
) -> Result<(), String> {
    let items = build_chrome_menu_items(state);
    open_floating_menu(app, state, "chrome", x, y, true, 276.0, items)
}

pub fn show_shield_menu(
    app: &AppHandle,
    state: &Arc<AppState>,
    x: f64,
    y: f64,
) -> Result<(), String> {
    let items = build_shield_menu_items(state);
    open_floating_menu(app, state, "shield", x, y, true, 286.0, items)
}


pub fn show_google_account_menu(
    app: &AppHandle,
    state: &Arc<AppState>,
    x: f64,
    y: f64,
) -> Result<(), String> {
    let ga = state.storage.get_google_accounts();
    let active = ga
        .active_email
        .as_deref()
        .and_then(|em| ga.accounts.iter().find(|a| a.email.eq_ignore_ascii_case(em)));

    let mut items: Vec<serde_json::Value> = Vec::new();
    if let Some(acc) = active {
        let initial = acc
            .name
            .chars()
            .next()
            .or_else(|| acc.email.chars().next())
            .unwrap_or('G')
            .to_uppercase()
            .to_string();
        items.push(json!({
            "kind": "profileHeader",
            "title": acc.name,
            "subtitle": if acc.email == "signed-in@google" { "Signed in".to_string() } else { acc.email.clone() },
            "avatar": acc.avatar_data_url,
            "initial": initial
        }));
        items.push(json!({ "kind": "sep" }));
        items.push(json!({ "kind": "item", "id": "gacc:manage", "icon": "public", "label": "Manage your Google Account" }));
        items.push(json!({ "kind": "item", "id": "gacc:gmail", "icon": "send", "label": "Gmail" }));
        items.push(json!({ "kind": "item", "id": "gacc:passwords", "icon": "key", "label": "Passwords & Autofill" }));
    } else {
        items.push(json!({
            "kind": "profileHeader",
            "title": "Not signed in",
            "subtitle": "Sign in to sync your Google profile photo",
            "avatar": "",
            "initial": "G"
        }));
        items.push(json!({ "kind": "sep" }));
        items.push(json!({ "kind": "item", "id": "gacc:signin", "icon": "public", "label": "Sign in to Google" }));
    }

    let others: Vec<_> = ga
        .accounts
        .iter()
        .filter(|a| {
            ga.active_email
                .as_deref()
                .map(|em| !a.email.eq_ignore_ascii_case(em))
                .unwrap_or(true)
        })
        .collect();

    if !others.is_empty() {
        items.push(json!({ "kind": "sep" }));
        items.push(json!({ "kind": "section", "label": "Switch account" }));
        for acc in others.into_iter().take(6) {
            let initial = acc
                .name
                .chars()
                .next()
                .or_else(|| acc.email.chars().next())
                .unwrap_or('G')
                .to_uppercase()
                .to_string();
            items.push(json!({
                "kind": "account",
                "id": format!("gacc:switch:{}", acc.email),
                "label": acc.name,
                "sub": acc.email,
                "avatar": acc.avatar_data_url,
                "initial": initial
            }));
        }
    }

    items.push(json!({ "kind": "sep" }));
    items.push(json!({ "kind": "item", "id": "gacc:add", "icon": "add", "label": "Add another account" }));
    if active.is_some() {
        items.push(json!({ "kind": "item", "id": "gacc:signout", "icon": "power_settings_new", "label": "Sign out", "danger": true }));
    }

    open_floating_menu(app, state, "google_account", x, y, true, 296.0, items)
}

pub fn show_site_security_menu(
    app: &AppHandle,
    state: &Arc<AppState>,
    x: f64,
    y: f64,
) -> Result<(), String> {
    let snap = state.snapshot();
    let active_tab = snap
        .active_tab_id
        .as_deref()
        .and_then(|aid| snap.tabs.iter().find(|t| t.id == aid));
    let url = active_tab.map(|t| t.url.clone()).unwrap_or_default();
    let is_internal = omnibox::is_internal_url(&url);
    let is_https = url.starts_with("https://");
    let host = extract_host(&url).unwrap_or_else(|| "Velo Browser".into());
    let zoom_pct = active_tab
        .map(|t| (t.zoom * 100.0).round() as i32)
        .unwrap_or(100);

    let (badge, tone, icon, sub) = if is_internal {
        ("Internal", "accent", "bolt", "Verified Velo browser page")
    } else if is_https {
        ("Secure", "success", "lock", "Connection encrypted with HTTPS")
    } else {
        ("Not Secure", "warn", "warning", "Unencrypted HTTP connection")
    };

    let mut items = vec![
        json!({
            "kind": "header",
            "icon": icon,
            "title": truncate_preview(&host, 28),
            "subtitle": sub,
            "badge": badge,
            "badgeTone": tone
        }),
        json!({ "kind": "sep" }),
    ];

    if !is_internal {
        items.push(json!({ "kind": "item", "id": "site:copy_url", "icon": "content_copy", "label": "Copy Page URL" }));
        if zoom_pct != 100 {
            items.push(json!({ "kind": "item", "id": "menu:zoom_reset", "icon": "search", "label": format!("Reset Zoom ({}% -> 100%)", zoom_pct) }));
        }
        let is_wl = state
            .shield
            .read()
            .map(|sh| sh.is_whitelisted(&host))
            .unwrap_or(false);
        items.push(json!({
            "kind": "item",
            "id": "shield:toggle_site",
            "icon": "shield",
            "label": if is_wl { "Resume Velo Shield on Site" } else { "Pause Velo Shield on Site" }
        }));
        items.push(json!({ "kind": "sep" }));
    }

    items.push(json!({ "kind": "item", "id": "shield:settings", "icon": "settings", "label": "Site & Privacy Settings" }));
    open_floating_menu(app, state, "security", x, y, false, 290.0, items)
}

pub fn show_downloads_menu(
    app: &AppHandle,
    state: &Arc<AppState>,
    x: f64,
    y: f64,
) -> Result<(), String> {
    show_downloads_menu_opts(app, state, x, y, false)
}

pub fn show_downloads_menu_opts(
    app: &AppHandle,
    state: &Arc<AppState>,
    x: f64,
    y: f64,
    force_open: bool,
) -> Result<(), String> {
    let items = build_downloads_menu_items(state);
    open_floating_menu_opts(app, state, "downloads", x, y, true, 326.0, items, force_open)
}

fn build_downloads_menu_items(state: &Arc<AppState>) -> Vec<Value> {
    let list = state.storage.get_downloads().unwrap_or_default();
    let active_map = state
        .active_downloads
        .read()
        .map(|m| m.clone())
        .unwrap_or_default();
    let in_progress = active_map.len();
    let mut items = vec![json!({
        "kind": "header",
        "icon": "download",
        "title": "Recent Downloads",
        "subtitle": if in_progress > 0 {
            format!("{} downloading...", in_progress)
        } else if list.is_empty() {
            "No files yet".into()
        } else {
            format!("{} item(s)", list.len())
        },
        "badge": if in_progress > 0 { "Active" } else { "" },
        "badgeTone": "accent"
    })];

    if list.is_empty() {
        items.push(json!({ "kind": "empty", "label": "Downloaded files will appear here" }));
    } else {
        items.push(json!({ "kind": "sep" }));
        for d in list.iter().take(7) {
            if let Some(act) = active_map.get(&d.id) {
                let finishing = act.total_bytes > 0 && act.received_bytes >= act.total_bytes;
                let pct = if act.total_bytes > 0 {
                    Some(((act.received_bytes as f64 / act.total_bytes as f64) * 100.0).clamp(0.0, 99.0))
                } else {
                    None
                };
                let sub = if finishing {
                    format!("{}  •  Finishing...", format_bytes(act.total_bytes))
                } else {
                    match pct {
                        Some(p) => format!(
                            "{} / {}  •  {:.0}%",
                            format_bytes(act.received_bytes),
                            format_bytes(act.total_bytes),
                            p
                        ),
                        None if act.received_bytes > 0 => {
                            format!("{}  •  Downloading...", format_bytes(act.received_bytes))
                        }
                        None => "Downloading...".to_string(),
                    }
                };
                items.push(json!({
                    "kind": "downloadActive",
                    "id": format!("dl:cancel:{}", d.id),
                    "label": truncate_preview(&d.filename, 28),
                    "sub": sub,
                    "percent": pct
                }));
            } else {
                let is_blocked = d.status.to_ascii_lowercase().contains("blocked");
                let is_deleted = d.status == "completed"
                    && (d.path.is_empty() || !std::path::Path::new(&d.path).is_file());
                let display_status = if d.status == "downloading" {
                    "completed"
                } else if is_deleted {
                    "Deleted"
                } else {
                    d.status.as_str()
                };
                let sub = if display_status == "canceled" {
                    "Canceled".to_string()
                } else if display_status == "failed" {
                    "Failed".to_string()
                } else if is_deleted {
                    if d.size_bytes > 0 {
                        format!("{}  •  Deleted", format_bytes(d.size_bytes))
                    } else {
                        "Deleted".to_string()
                    }
                } else {
                    format!("{}  •  {}", format_bytes(d.size_bytes), display_status)
                };
                let can_redownload = !is_blocked && !d.url.is_empty();
                let disabled = is_blocked
                    || ((d.status == "canceled" || d.status == "failed" || is_deleted)
                        && !can_redownload);
                items.push(json!({
                    "kind": "item",
                    "id": format!("dl:open:{}", d.id),
                    "icon": if d.status == "canceled" { "close" } else { "folder_open" },
                    "label": truncate_preview(&d.filename, 30),
                    "sub": sub,
                    "disabled": disabled
                }));
            }
        }
    }

    items.push(json!({ "kind": "sep" }));
    items.push(json!({ "kind": "item", "id": "dl:open_folder", "icon": "folder_open", "label": "Open Downloads Folder" }));
    items.push(json!({ "kind": "item", "id": "dl:show_all", "icon": "download", "label": "Show All Downloads", "kbd": "Ctrl+J" }));
    let has_clearable = list
        .iter()
        .any(|d| d.status != "downloading" && !active_map.contains_key(&d.id));
    if has_clearable {
        items.push(json!({ "kind": "item", "id": "dl:clear_all", "icon": "delete", "label": "Clear Downloads List", "danger": true }));
    }
    items
}

pub fn refresh_downloads_menu_if_open(app: &AppHandle, state: &Arc<AppState>) {
    let is_dl_open = state
        .active_native_menu
        .read()
        .ok()
        .and_then(|g| g.clone())
        .as_deref()
        == Some("downloads");
    if !is_dl_open {
        return;
    }
    let Some(menu_win) = app.get_webview_window("velo-menu") else {
        return;
    };
    if !menu_win.is_visible().unwrap_or(false) {
        return;
    }
    let (theme, accent_color) = theme_meta(state);
    let payload = json!({
        "menuKey": "downloads",
        "width": 326.0,
        "theme": theme,
        "accentColor": accent_color,
        "items": build_downloads_menu_items(state),
    });
    if let Ok(mut p) = state.current_menu_payload.write() {
        *p = payload.clone();
    }
    let _ = app.emit_to("velo-menu", "menu:render", &payload);
}

pub fn show_flow_menu(
    app: &AppHandle,
    state: &Arc<AppState>,
    x: f64,
    y: f64,
) -> Result<(), String> {
    let status = state.flow.status();
    let feed = state.storage.get_flow_items(5).unwrap_or_default();
    let active_web = state
        .active_tab_id
        .read()
        .ok()
        .and_then(|aid| aid.clone())
        .and_then(|aid| {
            state
                .tabs
                .read()
                .ok()
                .and_then(|tabs| tabs.iter().find(|t| t.id == aid).cloned())
        })
        .filter(|t| !omnibox::is_internal_url(&t.url))
        .is_some();

    let mut items = vec![
        json!({
            "kind": "header",
            "icon": "sync",
            "title": "Velo Flow",
            "subtitle": if status.cloud_active {
                status.cloud_relay_url.trim_start_matches("https://").to_string()
            } else {
                "Cloudflare Relay not configured".to_string()
            },
            "badge": if status.cloud_connected {
                "Cloud Live".to_string()
            } else if status.cloud_active {
                "Connecting".to_string()
            } else {
                "Setup".to_string()
            },
            "badgeTone": if status.cloud_connected { "success" } else { "" }
        }),
        json!({ "kind": "sep" }),
        json!({ "kind": "item", "id": "flow:send_tab", "icon": "send", "label": "Send Active Tab to Flow", "disabled": !active_web }),
        json!({ "kind": "item", "id": "flow:open_page", "icon": "open_in_new", "label": "Open Flow & Pair Device", "kbd": "Ctrl+Shift+F" }),
    ];

    if !feed.is_empty() {
        items.push(json!({ "kind": "sep" }));
        for it in feed.iter().take(5) {
            let preview = it
                .title
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&it.content);
            items.push(json!({
                "kind": "item",
                "id": format!("flow:item:{}", it.id),
                "icon": if it.kind == "link" { "link" } else { "content_copy" },
                "label": truncate_preview(preview, 32),
                "sub": format!("From {}", it.sender_name)
            }));
        }
    }

    open_floating_menu(app, state, "flow", x, y, true, 304.0, items)
}

pub fn show_extensions_menu(
    app: &AppHandle,
    state: &Arc<AppState>,
    x: f64,
    y: f64,
) -> Result<(), String> {
    let items = build_extensions_menu_items(state);
    open_floating_menu(app, state, "extensions", x, y, true, 304.0, items)
}

pub fn show_single_extension_menu(
    app: &AppHandle,
    state: &Arc<AppState>,
    ext_id: &str,
    x: f64,
    y: f64,
) -> Result<(), String> {
    let menu_key = format!("ext:{}", ext_id);
    let scripts = state
        .userscripts_cache
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();
    let Some(sc) = scripts.into_iter().find(|x| x.id == ext_id) else {
        return Err("Extension not found".into());
    };
    let img = extension_icon_src(&sc.id, &sc.name, &sc.icon, sc.enabled);

    let mut items = vec![
        json!({
            "kind": "header",
            "icon": if img.is_none() { "extension" } else { "" },
            "img": img,
            "title": truncate_preview(&sc.name, 26),
            "subtitle": truncate_preview(&sc.description, 40),
            "badge": if sc.enabled { "Active" } else { "Paused" },
            "badgeTone": if sc.enabled { "success" } else { "warn" }
        }),
        json!({ "kind": "sep" }),
        json!({
            "kind": "toggle",
            "id": format!("ext:toggle:{}", sc.id),
            "icon": "power_settings_new",
            "label": "Enable Extension",
            "checked": sc.enabled
        }),
        json!({ "kind": "item", "id": "ext:reload_tab", "icon": "refresh", "label": "Reload Current Tab" }),
        json!({ "kind": "sep" }),
        json!({ "kind": "item", "id": "ext:manage", "icon": "settings", "label": "Manage Extensions" }),
    ];
    if !sc.built_in {
        items.push(json!({ "kind": "item", "id": format!("ext:remove:{}", sc.id), "icon": "delete", "label": "Uninstall Extension", "danger": true }));
    }
    open_floating_menu(app, state, &menu_key, x, y, true, 286.0, items)
}

pub fn show_page_context_menu(
    app: &AppHandle,
    state: &Arc<AppState>,
    ctx: PageContextMenuData,
) -> Result<(), String> {
    let (can_back, can_fwd) = state
        .tabs
        .read()
        .ok()
        .and_then(|tabs| {
            tabs.iter()
                .find(|t| t.id == ctx.tab_id)
                .map(|t| (t.can_go_back, t.can_go_forward))
        })
        .unwrap_or((false, false));

    let insets = state.insets.read().map(|g| *g).unwrap_or_default();
    let ax = insets.left + ctx.client_x;
    let ay = insets.top + ctx.client_y;

    let has_sel = !ctx.selection.trim().is_empty();
    let has_link = !ctx.link_url.trim().is_empty();
    let sel_preview = truncate_preview(&ctx.selection, 22);

    if let Ok(mut guard) = state.last_context_menu.write() {
        *guard = Some(ctx);
    }

    let mut items = vec![
        json!({
            "kind": "pillBar",
            "buttons": [
                { "id": "pctx:back", "icon": "arrow_back", "title": "Back", "disabled": !can_back },
                { "id": "pctx:forward", "icon": "arrow_forward", "title": "Forward", "disabled": !can_fwd },
                { "id": "pctx:reload", "icon": "refresh", "title": "Reload" },
                { "id": "pctx:inspect", "icon": "code", "title": "Inspect Element" }
            ]
        }),
        json!({ "kind": "sep" }),
    ];

    if has_sel {
        items.push(json!({ "kind": "item", "id": "pctx:gemini_ask_sel", "icon": "gemini", "label": format!("Ask Gemini: \"{}\"", sel_preview) }));
        items.push(json!({ "kind": "item", "id": "pctx:gemini_explain_sel", "icon": "gemini", "label": "Explain Selection with Gemini" }));
        items.push(json!({ "kind": "item", "id": "pctx:gemini_summarize_sel", "icon": "gemini", "label": "Summarize Selection" }));
        items.push(json!({ "kind": "item", "id": "pctx:copy_sel", "icon": "content_copy", "label": "Copy", "kbd": "Ctrl+C" }));
        items.push(json!({ "kind": "sep" }));
    }

    items.push(json!({ "kind": "item", "id": "pctx:gemini_read_page", "icon": "gemini", "label": "Read Page in Gemini" }));
    items.push(json!({ "kind": "item", "id": "pctx:gemini_summarize_page", "icon": "gemini", "label": "Summarize Page in Gemini" }));

    if has_link {
        items.push(json!({ "kind": "sep" }));
        items.push(json!({ "kind": "item", "id": "pctx:open_link_tab", "icon": "open_in_new", "label": "Open Link in New Tab" }));
        items.push(json!({ "kind": "item", "id": "pctx:open_link_incog", "icon": "visibility_off", "label": "Open Link in Incognito" }));
        items.push(json!({ "kind": "item", "id": "pctx:copy_link", "icon": "link", "label": "Copy Link Address" }));
    }

    items.push(json!({ "kind": "sep" }));
    items.push(json!({ "kind": "item", "id": "pctx:send_flow", "icon": "send", "label": "Send Page to Velo Flow" }));
    items.push(json!({ "kind": "item", "id": "pctx:inspect", "icon": "code", "label": "Inspect Element", "kbd": "F12" }));

    // Clear active menu key first so rapid right-clicks always reopen at the new cursor position
    if let Ok(mut active) = state.active_native_menu.write() {
        *active = None;
    }
    if let Ok(mut last) = state.last_menu_closed.write() {
        *last = None;
    }
    open_floating_menu(app, state, "page-ctx", ax, ay, false, 266.0, items)
}

pub fn show_tab_context_menu(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
    x: f64,
    y: f64,
) -> Result<(), String> {
    let snap = state.snapshot();
    let Some(tab) = snap.tabs.iter().find(|t| t.id == tab_id) else {
        return Err("Tab not found".into());
    };

    let mut items = vec![
        json!({ "kind": "item", "id": format!("tabctx:reload:{}", tab_id), "icon": "refresh", "label": "Reload Tab", "kbd": "Ctrl+R" }),
        json!({ "kind": "item", "id": format!("tabctx:duplicate:{}", tab_id), "icon": "tab", "label": "Duplicate Tab" }),
        json!({ "kind": "item", "id": format!("tabctx:pin:{}", tab_id), "icon": "bookmark", "label": if tab.is_pinned { "Unpin Tab" } else { "Pin Tab" } }),
        json!({ "kind": "item", "id": format!("tabctx:mute:{}", tab_id), "icon": "visibility_off", "label": if tab.is_muted { "Unmute Site" } else { "Mute Site" } }),
        json!({ "kind": "item", "id": format!("tabctx:sleep:{}", tab_id), "icon": "bedtime", "label": "Sleep Tab (Free RAM)" }),
        json!({ "kind": "sep" }),
        json!({ "kind": "item", "id": format!("tabctx:newgroup:{}", tab_id), "icon": "add", "label": "Add to New Group..." }),
    ];

    for g in &snap.groups {
        items.push(json!({
            "kind": "item",
            "id": format!("tabctx:joingroup:{}:{}", tab_id, g.id),
            "dotColor": group_color_hex(&g.color),
            "label": format!("Move to \"{}\"", truncate_preview(&g.name, 22))
        }));
    }
    if tab.group_id.is_some() {
        items.push(json!({ "kind": "item", "id": format!("tabctx:leavegroup:{}", tab_id), "icon": "remove", "label": "Remove from Group" }));
    }

    items.push(json!({ "kind": "sep" }));
    items.push(json!({ "kind": "item", "id": format!("tabctx:flow:{}", tab_id), "icon": "send", "label": "Send Tab to Velo Flow" }));
    items.push(json!({ "kind": "sep" }));
    items.push(json!({ "kind": "item", "id": format!("tabctx:close:{}", tab_id), "icon": "close", "label": "Close Tab", "kbd": "Ctrl+W" }));
    items.push(json!({ "kind": "item", "id": format!("tabctx:close_others:{}", tab_id), "icon": "close", "label": "Close Other Tabs" }));
    items.push(json!({ "kind": "item", "id": format!("tabctx:close_right:{}", tab_id), "icon": "close", "label": "Close Tabs to Right" }));

    if let Ok(mut active) = state.active_native_menu.write() {
        *active = None;
    }
    if let Ok(mut last) = state.last_menu_closed.write() {
        *last = None;
    }
    open_floating_menu(app, state, "tab-ctx", x, y, false, 248.0, items)
}

fn refresh_open_menu_if_needed(app: &AppHandle, state: &Arc<AppState>) {
    let cur = state.active_native_menu.read().ok().and_then(|g| g.clone());
    let Some(key) = cur else {
        return;
    };
    let (theme, accent_color) = theme_meta(state);
    let (width, items) = match key.as_str() {
        "chrome" => (276.0, build_chrome_menu_items(state)),
        "shield" => (286.0, build_shield_menu_items(state)),
        "extensions" => (304.0, build_extensions_menu_items(state)),
        _ => return,
    };
    let payload = json!({
        "menuKey": key,
        "width": width,
        "theme": theme,
        "accentColor": accent_color,
        "items": items,
    });
    if let Ok(mut p) = state.current_menu_payload.write() {
        *p = payload.clone();
    }
    let _ = app.emit_to("velo-menu", "menu:render", &payload);
}

pub fn handle_menu_event(app: &AppHandle, state: &Arc<AppState>, id: &str) {
    handle_menu_event_opts(app, state, id, false);
}

pub fn handle_menu_event_opts(app: &AppHandle, state: &Arc<AppState>, id: &str, keep_open: bool) {
    if !keep_open {
        close_floating_menu(app, state);
    }

    let app_c = app.clone();
    let state_c = state.clone();
    let id_str = id.to_string();

    tauri::async_runtime::spawn(async move {
        let active_tab = {
            let aid = state_c.active_tab_id.read().ok().and_then(|g| g.clone());
            let tabs = state_c.tabs.read().map(|g| g.clone()).unwrap_or_default();
            aid.and_then(|a| tabs.into_iter().find(|t| t.id == a))
        };

        let toast = |msg: &str| {
            let _ = app_c.emit_to("chrome", "ui:toast", msg.to_string());
        };

        match id_str.as_str() {
            "menu:newtab" => {
                let _ = browser::create_tab(&app_c, &state_c, Some("velo://newtab".into()), false, true, None);
            }
            "menu:incognito" => {
                let _ = browser::create_tab(&app_c, &state_c, Some("velo://newtab".into()), true, true, None);
            }
            "menu:reopen" => {
                let _ = crate::commands::reopen_closed_tab_core(&app_c, &state_c);
            }
            "menu:zoom_in" => {
                if let Some(t) = active_tab {
                    let _ = crate::commands::set_tab_zoom_core(&app_c, &state_c, &t.id, t.zoom + 0.1);
                }
            }
            "menu:zoom_out" => {
                if let Some(t) = active_tab {
                    let _ = crate::commands::set_tab_zoom_core(&app_c, &state_c, &t.id, t.zoom - 0.1);
                }
            }
            "menu:zoom_reset" => {
                if let Some(t) = active_tab {
                    let _ = crate::commands::set_tab_zoom_core(&app_c, &state_c, &t.id, 1.0);
                }
            }
            "menu:gemini" => {
                let _ = app_c.emit_to("chrome", "ui:toggle_gemini", true);
            }
            "menu:flow" | "flow:open_page" => {
                let _ = browser::create_tab(&app_c, &state_c, Some("velo://flow".into()), false, true, None);
            }
            "menu:history" => {
                let _ = browser::create_tab(&app_c, &state_c, Some("velo://history".into()), false, true, None);
            }
            "menu:bookmarks" => {
                let _ = browser::create_tab(&app_c, &state_c, Some("velo://bookmarks".into()), false, true, None);
            }
            "menu:downloads" | "dl:show_all" => {
                let _ = app_c.emit_to("chrome", "downloads:seen", true);
                let _ = browser::create_tab(&app_c, &state_c, Some("velo://downloads".into()), false, true, None);
            }
            "menu:passwords" => {
                let _ = browser::create_tab(&app_c, &state_c, Some("velo://passwords".into()), false, true, None);
            }
            "menu:extensions" | "ext:manage" => {
                let _ = browser::create_tab(&app_c, &state_c, Some("velo://extensions".into()), false, true, None);
            }
            "menu:settings" | "shield:settings" => {
                let _ = browser::create_tab(&app_c, &state_c, Some("velo://settings".into()), false, true, None);
            }
            "menu:find" => {
                let _ = app_c.emit_to("chrome", "ui:toggle_find", true);
            }
            "menu:print" => {
                if let Some(t) = active_tab {
                    let label = browser::webview_label_for_tab(&t.id);
                    if let Some(wv) = app_c.get_webview(&label) {
                        let _ = wv.print();
                    }
                }
            }
            "menu:devtools" => {
                if let Some(t) = active_tab.filter(|t| !omnibox::is_internal_url(&t.url)) {
                    let label = browser::webview_label_for_tab(&t.id);
                    if let Some(wv) = app_c.get_webview(&label) {
                        if wv.is_devtools_open() {
                            wv.close_devtools();
                        } else {
                            wv.open_devtools();
                        }
                    }
                } else if let Some(wv) = app_c.get_webview("chrome") {
                    if wv.is_devtools_open() {
                        wv.close_devtools();
                    } else {
                        wv.open_devtools();
                    }
                }
            }
            "menu:sleep_all" => {
                let n = browser::sleep_all_background_tabs(&app_c, &state_c);
                toast(&format!("Slept {} background tab(s)", n));
            }
            "menu:fullscreen" => {
                if let Some(win) = app_c.get_window("main") {
                    let cur = win.is_fullscreen().unwrap_or(false);
                    let _ = win.set_fullscreen(!cur);
                }
            }
            "site:copy_url" => {
                if let Some(t) = active_tab {
                    if let Some(wv) = app_c.get_webview("chrome") {
                        let txt = serde_json::to_string(&t.url).unwrap_or_else(|_| "\"\"".into());
                        let _ = wv.eval(&format!("navigator.clipboard?.writeText({}).catch(()=>{{}});", txt));
                    }
                    toast("URL copied");
                }
            }
            "shield:toggle_master" => {
                if let Ok(mut cfg) = state_c.settings.write() {
                    cfg.shield_enabled = !cfg.shield_enabled;
                    let next_enabled = cfg.shield_enabled;
                    let _ = state_c.storage.save_settings(&cfg);
                    let _ = app_c.emit_to("chrome", "settings:updated", &*cfg);
                    drop(cfg);
                    toast(if next_enabled { "Velo Shield enabled" } else { "Velo Shield paused" });
                }
            }
            "shield:toggle_site" => {
                if let Some(t) = active_tab {
                    if let Some(h) = extract_host(&t.url) {
                        let currently_wl = state_c
                            .shield
                            .read()
                            .map(|sh| sh.is_whitelisted(&h))
                            .unwrap_or(false);
                        let _ = state_c.storage.set_shield_whitelist(&h, !currently_wl);
                        let wl = state_c.storage.get_shield_whitelist().unwrap_or_default();
                        let custom = state_c
                            .settings
                            .read()
                            .map(|g| g.custom_blocklist.clone())
                            .unwrap_or_default();
                        if let Ok(mut sh) = state_c.shield.write() {
                            sh.update_rules(&custom, &wl);
                        }
                        let _ = browser::recreate_tab_webview_for_reload(&app_c, &state_c, &t.id);
                        toast(&format!(
                            "Shield {} for {}",
                            if !currently_wl { "paused" } else { "resumed" },
                            h
                        ));
                    }
                }
            }
            "shield:update_lists" => {
                toast("Updating filter lists...");
                match crate::shield::fetch_live_adblock_lists().await {
                    Ok(domains) => {
                        if let Ok(ts) = state_c.storage.replace_shield_feed_domains(&domains) {
                            let count = if let Ok(mut sh) = state_c.shield.write() {
                                sh.load_feed_domains(domains, ts);
                                sh.total_rules_count()
                            } else {
                                0
                            };
                            toast(&format!("Filter lists updated ({} rules active)", count));
                        }
                    }
                    Err(e) => toast(&format!("Update failed: {}", e)),
                }
            }
            "dl:clear_all" => {
                let _ = app_c.emit_to("chrome", "downloads:seen", true);
                let active_ids: Vec<String> = state_c
                    .active_downloads
                    .read()
                    .map(|m| m.keys().cloned().collect())
                    .unwrap_or_default();
                if state_c.storage.clear_downloads_except(&active_ids).is_ok() {
                    let _ = app_c.emit_to("chrome", "downloads:updated", Value::Null);
                    toast("Downloads list cleared");
                }
            }
            "dl:open_folder" => {
                let _ = app_c.emit_to("chrome", "downloads:seen", true);
                let dir = state_c
                    .settings
                    .read()
                    .map(|g| g.download_dir.clone())
                    .unwrap_or_default();
                let _ = open::that(&dir);
            }
            "flow:send_tab" => {
                if let Some(t) = active_tab {
                    let dev = state_c
                        .settings
                        .read()
                        .map(|g| g.flow_device_name.clone())
                        .unwrap_or_else(|_| "Desktop".into());
                    let title = if t.title.is_empty() { None } else { Some(t.title) };
                    if let Ok(item) = state_c.flow.state.create_text_item(t.url, title, dev, false) {
                        state_c.flow.push_item_to_cloud_bg(item);
                        toast("Active tab sent to Velo Flow");
                    }
                }
            }
            "pctx:gemini_ask_sel"
            | "pctx:gemini_explain_sel"
            | "pctx:gemini_summarize_sel"
            | "pctx:gemini_read_page"
            | "pctx:gemini_summarize_page" => {
                let ctx = state_c.last_context_menu.read().ok().and_then(|g| g.clone());
                let _ = app_c.emit_to("chrome", "ui:open_gemini", true);

                let (prefix, auto_send, use_selection_only) = match id_str.as_str() {
                    "pctx:gemini_ask_sel" => (
                        "I selected this text on the webpage I am viewing. Help me with it:",
                        false,
                        true,
                    ),
                    "pctx:gemini_explain_sel" => (
                        "Explain this selected text clearly in the context of the webpage:",
                        true,
                        true,
                    ),
                    "pctx:gemini_summarize_sel" => (
                        "Summarize this selected text concisely:",
                        true,
                        true,
                    ),
                    "pctx:gemini_summarize_page" => (
                        "Summarize the key points of this webpage I am currently viewing concisely:",
                        true,
                        false,
                    ),
                    _ => (
                        "Here is the webpage I am currently viewing in my browser. Wait for my question or tell me what stands out:",
                        false,
                        false,
                    ),
                };

                let sel_override = if use_selection_only {
                    ctx.as_ref().map(|c| c.selection.clone())
                } else {
                    None
                };

                match crate::commands::send_active_page_to_gemini_core(
                    &app_c,
                    &state_c,
                    Some(prefix.to_string()),
                    auto_send,
                    sel_override,
                )
                .await
                {
                    Ok(msg) => toast(&msg),
                    Err(e) => toast(&e),
                }
            }
            "pctx:copy_sel" => {
                if let Some(ctx) = state_c.last_context_menu.read().ok().and_then(|g| g.clone()) {
                    let label = browser::webview_label_for_tab(&ctx.tab_id);
                    if let Some(wv) = app_c.get_webview(&label) {
                        let txt = serde_json::to_string(&ctx.selection).unwrap_or_else(|_| "\"\"".into());
                        let _ = wv.eval(&format!(
                            "(function(){{ const t={}; if(navigator.clipboard) navigator.clipboard.writeText(t).catch(()=>{{}}); else document.execCommand('copy'); }})();",
                            txt
                        ));
                    }
                    toast("Copied selection");
                }
            }
            "pctx:open_link_tab" => {
                if let Some(ctx) = state_c.last_context_menu.read().ok().and_then(|g| g.clone()) {
                    if !ctx.link_url.is_empty() {
                        let _ = browser::create_tab(&app_c, &state_c, Some(ctx.link_url), false, true, None);
                    }
                }
            }
            "pctx:open_link_incog" => {
                if let Some(ctx) = state_c.last_context_menu.read().ok().and_then(|g| g.clone()) {
                    if !ctx.link_url.is_empty() {
                        let _ = browser::create_tab(&app_c, &state_c, Some(ctx.link_url), true, true, None);
                    }
                }
            }
            "pctx:copy_link" => {
                if let Some(ctx) = state_c.last_context_menu.read().ok().and_then(|g| g.clone()) {
                    let label = browser::webview_label_for_tab(&ctx.tab_id);
                    if let Some(wv) = app_c.get_webview(&label) {
                        let txt = serde_json::to_string(&ctx.link_url).unwrap_or_else(|_| "\"\"".into());
                        let _ = wv.eval(&format!(
                            "(function(){{ const t={}; if(navigator.clipboard) navigator.clipboard.writeText(t).catch(()=>{{}}); else document.execCommand('copy'); }})();",
                            txt
                        ));
                    }
                    toast("Link copied");
                }
            }
            "pctx:back" => {
                if let Some(ctx) = state_c.last_context_menu.read().ok().and_then(|g| g.clone()) {
                    let _ = browser::navigate_history_step(&app_c, &state_c, &ctx.tab_id, -1);
                }
            }
            "pctx:forward" => {
                if let Some(ctx) = state_c.last_context_menu.read().ok().and_then(|g| g.clone()) {
                    let _ = browser::navigate_history_step(&app_c, &state_c, &ctx.tab_id, 1);
                }
            }
            "pctx:reload" => {
                if let Some(ctx) = state_c.last_context_menu.read().ok().and_then(|g| g.clone()) {
                    let _ = crate::commands::reload_tab_core(&app_c, &state_c, &ctx.tab_id);
                }
            }
            "pctx:send_flow" => {
                if let Some(ctx) = state_c.last_context_menu.read().ok().and_then(|g| g.clone()) {
                    let dev = state_c
                        .settings
                        .read()
                        .map(|g| g.flow_device_name.clone())
                        .unwrap_or_else(|_| "Desktop".into());
                    let title = if ctx.page_title.is_empty() { None } else { Some(ctx.page_title) };
                    if let Ok(item) = state_c.flow.state.create_text_item(ctx.page_url, title, dev, false) {
                        state_c.flow.push_item_to_cloud_bg(item);
                        toast("Page sent to Velo Flow");
                    }
                }
            }
            "pctx:inspect" => {
                if let Some(ctx) = state_c.last_context_menu.read().ok().and_then(|g| g.clone()) {
                    let label = browser::webview_label_for_tab(&ctx.tab_id);
                    if let Some(wv) = app_c.get_webview(&label) {
                        wv.open_devtools();
                    }
                }
            }
            "ext:webstore" => {
                let cws = format!("https://{}{}", "chromewebstore.google.com", "/category/extensions");
                let _ = browser::create_tab(&app_c, &state_c, Some(cws), false, true, None);
            }
            "ext:reload_tab" => {
                if let Some(t) = active_tab {
                    let _ = crate::commands::reload_tab_core(&app_c, &state_c, &t.id);
                }
            }
            _ => {
                if let Some(eid) = id_str.strip_prefix("ext:open_ublock:") {
                    let (ax, ay, _) = state_c.current_menu_anchor.read().map(|g| *g).unwrap_or((1100.0, 82.0, true));
                    let _ = browser::open_or_toggle_ublock_popup(&app_c, &state_c, eid.to_string(), ax, ay - 6.0);
                } else if id_str == "gacc:signin" {
                    let u = format!("{}://{}/ServiceLogin", "https", "accounts.google.com");
                    let _ = browser::create_tab(&app_c, &state_c, Some(u), false, true, None);
                } else if id_str == "gacc:add" {
                    let u = format!("{}://{}/AddSession", "https", "accounts.google.com");
                    let _ = browser::create_tab(&app_c, &state_c, Some(u), false, true, None);
                } else if id_str == "gacc:manage" {
                    let u = format!("{}://{}", "https", "myaccount.google.com");
                    let _ = browser::create_tab(&app_c, &state_c, Some(u), false, true, None);
                } else if id_str == "gacc:gmail" {
                    let u = format!("{}://{}", "https", "mail.google.com");
                    let _ = browser::create_tab(&app_c, &state_c, Some(u), false, true, None);
                } else if id_str == "gacc:passwords" {
                    let _ = browser::create_tab(&app_c, &state_c, Some("velo://passwords".into()), false, true, None);
                } else if id_str == "gacc:signout" {
                    if let Ok(next) = state_c.storage.clear_active_google_account() {
                        let _ = app_c.emit_to("chrome", "google_accounts:updated", &next);
                    }
                    let u = format!("{}://{}/Logout", "https", "accounts.google.com");
                    let _ = browser::create_tab(&app_c, &state_c, Some(u), false, true, None);
                } else if let Some(email) = id_str.strip_prefix("gacc:switch:") {
                    if let Ok(next) = state_c.storage.set_active_google_account(email) {
                        let _ = app_c.emit_to("chrome", "google_accounts:updated", &next);
                    }
                    let enc: String = url::form_urlencoded::byte_serialize(email.as_bytes()).collect();
                    let u = format!("{}://{}/AccountChooser?Email={}", "https", "accounts.google.com", enc);
                    let _ = browser::create_tab(&app_c, &state_c, Some(u), false, true, None);
                } else if let Some(eid) = id_str.strip_prefix("ext:toggle:") {
                    let current = state_c
                        .userscripts_cache
                        .read()
                        .ok()
                        .and_then(|list| list.iter().find(|x| x.id == eid).map(|x| (x.name.clone(), x.enabled)));
                    if let Some((name, was_enabled)) = current {
                        let next_state = !was_enabled;
                        if state_c.storage.toggle_userscript(eid, next_state).is_ok() {
                            state_c.refresh_userscripts_cache();
                            let _ = app_c.emit_to("chrome", "extensions:updated", true);
                            browser::emit_ublock_popup_state_if_visible(&app_c, &state_c);
                            if let Some(t) = active_tab {
                                let _ = browser::recreate_tab_webview_for_reload(&app_c, &state_c, &t.id);
                            }
                            toast(&format!("{} {}", name, if next_state { "enabled" } else { "disabled" }));
                        }
                    }
                } else if let Some(eid) = id_str.strip_prefix("ext:remove:") {
                    if state_c.storage.delete_userscript(eid).is_ok() {
                        state_c.refresh_userscripts_cache();
                        let _ = app_c.emit_to("chrome", "extensions:updated", true);
                        toast("Extension uninstalled");
                    }
                } else if let Some(dl_id) = id_str.strip_prefix("dl:cancel:") {
                    browser::cancel_active_download(&app_c, &state_c, dl_id);
                } else if let Some(dl_id) = id_str.strip_prefix("dl:open:") {
                    let _ = app_c.emit_to("chrome", "downloads:seen", true);
                    match browser::open_or_redownload_item(&app_c, &state_c, dl_id) {
                        Ok(outcome) if outcome == "opened_installer" => {
                            toast("Highlighted installer in Explorer — double-click to run");
                        }
                        Ok(_) => {}
                        Err(e) => toast(&e),
                    }
                } else if let Some(flow_id) = id_str.strip_prefix("flow:item:") {
                    if let Ok(list) = state_c.storage.get_flow_items(20) {
                        if let Some(item) = list.into_iter().find(|f| f.id == flow_id) {
                            if item.kind == "link" && (item.content.starts_with("http://") || item.content.starts_with("https://")) {
                                let _ = browser::create_tab(&app_c, &state_c, Some(item.content), false, true, None);
                            } else if let Some(ref fp) = item.file_path.as_ref().filter(|x| !x.is_empty()) {
                                let _ = crate::commands::open_path_core(&state_c, fp, true);
                            } else {
                                let _ = browser::create_tab(&app_c, &state_c, Some("velo://flow".into()), false, true, None);
                            }
                        }
                    }
                } else if let Some(rest) = id_str.strip_prefix("tabctx:") {
                    handle_tab_ctx_action(&app_c, &state_c, rest);
                }
            }
        }

        if keep_open {
            refresh_open_menu_if_needed(&app_c, &state_c);
        }
    });
}

fn handle_tab_ctx_action(app: &AppHandle, state: &Arc<AppState>, rest: &str) {
    if let Some(tid) = rest.strip_prefix("reload:") {
        let _ = crate::commands::reload_tab_core(app, state, tid);
    } else if let Some(tid) = rest.strip_prefix("duplicate:") {
        let tab = state.tabs.read().ok().and_then(|t| t.iter().find(|x| x.id == tid).cloned());
        if let Some(t) = tab {
            let _ = browser::create_tab(app, state, Some(t.url), t.is_incognito, true, t.group_id);
        }
    } else if let Some(tid) = rest.strip_prefix("pin:") {
        if let Ok(mut tabs) = state.tabs.write() {
            if let Some(pos) = tabs.iter().position(|t| t.id == tid) {
                let mut tab = tabs.remove(pos);
                tab.is_pinned = !tab.is_pinned;
                let pin_end = tabs.iter().take_while(|t| t.is_pinned).count();
                tabs.insert(pin_end, tab);
            }
        }
        state.emit_state(app);
    } else if let Some(tid) = rest.strip_prefix("mute:") {
        let mut new_muted = false;
        if let Ok(mut tabs) = state.tabs.write() {
            if let Some(t) = tabs.iter_mut().find(|t| t.id == tid) {
                t.is_muted = !t.is_muted;
                new_muted = t.is_muted;
            }
        }
        let label = browser::webview_label_for_tab(tid);
        if let Some(wv) = app.get_webview(&label) {
            let js = format!("document.querySelectorAll('audio,video').forEach(m => {{ m.muted = {}; }});", if new_muted { "true" } else { "false" });
            let _ = wv.eval(&js);
        }
        state.emit_state(app);
    } else if let Some(tid) = rest.strip_prefix("sleep:") {
        let _ = browser::sleep_tab(app, state, tid);
    } else if let Some(tid) = rest.strip_prefix("newgroup:") {
        let _ = app.emit_to("chrome", "ui:prompt_new_group", tid.to_string());
    } else if let Some(pair) = rest.strip_prefix("joingroup:") {
        if let Some((tid, gid)) = pair.split_once(':') {
            if let Ok(mut tabs) = state.tabs.write() {
                if let Some(t) = tabs.iter_mut().find(|t| t.id == tid) {
                    t.group_id = Some(gid.to_string());
                }
            }
            state.emit_state(app);
        }
    } else if let Some(tid) = rest.strip_prefix("leavegroup:") {
        if let Ok(mut tabs) = state.tabs.write() {
            if let Some(t) = tabs.iter_mut().find(|t| t.id == tid) {
                t.group_id = None;
            }
        }
        state.emit_state(app);
    } else if let Some(tid) = rest.strip_prefix("flow:") {
        let tab = state.tabs.read().ok().and_then(|t| t.iter().find(|x| x.id == tid).cloned());
        if let Some(t) = tab {
            let dev = state
                .settings
                .read()
                .map(|g| g.flow_device_name.clone())
                .unwrap_or_else(|_| "Desktop".into());
            let title = if t.title.is_empty() { None } else { Some(t.title) };
            if let Ok(item) = state.flow.state.create_text_item(t.url, title, dev, false) {
                state.flow.push_item_to_cloud_bg(item);
                let _ = app.emit_to("chrome", "ui:toast", "Tab sent to Velo Flow".to_string());
            }
        }
    } else if let Some(tid) = rest.strip_prefix("close:") {
        let _ = browser::close_tab(app, state, tid);
    } else if let Some(tid) = rest.strip_prefix("close_others:") {
        let to_close: Vec<String> = state
            .tabs
            .read()
            .map(|tabs| tabs.iter().filter(|t| t.id != tid && !t.is_pinned).map(|t| t.id.clone()).collect())
            .unwrap_or_default();
        for id in to_close {
            let _ = browser::close_tab(app, state, &id);
        }
    } else if let Some(tid) = rest.strip_prefix("close_right:") {
        let to_close: Vec<String> = state
            .tabs
            .read()
            .map(|tabs| {
                if let Some(pos) = tabs.iter().position(|t| t.id == tid) {
                    tabs[pos + 1..].iter().filter(|t| !t.is_pinned).map(|t| t.id.clone()).collect()
                } else {
                    vec![]
                }
            })
            .unwrap_or_default();
        for id in to_close {
            let _ = browser::close_tab(app, state, &id);
        }
    }
}

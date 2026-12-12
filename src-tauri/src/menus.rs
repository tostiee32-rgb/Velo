use crate::browser::{self, AppState, PageContextMenuData};
use crate::omnibox;
use crate::shield::extract_host;
use std::sync::Arc;
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::{AppHandle, Emitter, LogicalPosition, Manager};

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

fn should_suppress_reopen(state: &Arc<AppState>, menu_key: &str) -> bool {
    if let Ok(active) = state.active_native_menu.read() {
        if active.as_deref() == Some(menu_key) {
            return true;
        }
    }
    if let Ok(mut last) = state.last_menu_closed.write() {
        if let Some((ref prev_key, ts)) = *last {
            if prev_key == menu_key && ts.elapsed() < std::time::Duration::from_millis(420) {
                *last = None;
                return true;
            }
        }
    }
    false
}

fn popup_native_menu_at_guarded(
    win: &tauri::Window,
    state: &Arc<AppState>,
    menu_key: &str,
    menu: &tauri::menu::Menu<tauri::Wry>,
    x: f64,
    y: f64,
) -> Result<(), String> {
    if let Ok(mut active) = state.active_native_menu.write() {
        *active = Some(menu_key.to_string());
    }
    let res = win
        .popup_menu_at(menu, LogicalPosition::new(x, y))
        .map_err(|e| e.to_string());
    if let Ok(mut active) = state.active_native_menu.write() {
        if active.as_deref() == Some(menu_key) {
            *active = None;
        }
    }
    if let Ok(mut last) = state.last_menu_closed.write() {
        *last = Some((menu_key.to_string(), std::time::Instant::now()));
    }
    res
}

pub fn show_chrome_menu(
    app: &AppHandle,
    state: &Arc<AppState>,
    x: f64,
    y: f64,
) -> Result<(), String> {
    if should_suppress_reopen(state, "chrome") {
        return Ok(());
    }
    let Some(win) = app.get_window("main") else {
        return Err("Main window not found".into());
    };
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
        format!("Reopen Closed Tab ({})    Ctrl+Shift+T", snap.closed_tabs_count)
    } else {
        "Reopen Closed Tab    Ctrl+Shift+T".into()
    };

    let builder = MenuBuilder::new(app)
        .text("menu:newtab", "New Tab    Ctrl+T")
        .text("menu:incognito", "New Incognito Tab    Ctrl+Shift+N")
        .item(
            &MenuItemBuilder::with_id("menu:reopen", reopen_label)
                .enabled(snap.closed_tabs_count > 0)
                .build(app)
                .map_err(|e| e.to_string())?,
        )
        .separator()
        .item(
            &MenuItemBuilder::with_id(
                "menu:zoom_in",
                format!("Zoom In (+)  [{}%]", zoom_pct),
            )
            .enabled(has_active_web)
            .build(app)
            .map_err(|e| e.to_string())?,
        )
        .item(
            &MenuItemBuilder::with_id("menu:zoom_out", "Zoom Out (-)")
                .enabled(has_active_web)
                .build(app)
                .map_err(|e| e.to_string())?,
        )
        .item(
            &MenuItemBuilder::with_id("menu:zoom_reset", "Reset Zoom (100%)")
                .enabled(has_active_web && zoom_pct != 100)
                .build(app)
                .map_err(|e| e.to_string())?,
        )
        .separator()
        .text("menu:gemini", "Gemini AI Side Panel    Ctrl+Shift+G")
        .text("menu:flow", "Velo Flow Sync    Ctrl+Shift+F")
        .text("menu:history", "History    Ctrl+H")
        .text("menu:bookmarks", "Bookmarks Manager    Ctrl+Shift+O")
        .text("menu:downloads", "Downloads    Ctrl+J")
        .text("menu:passwords", "Passwords & Logins")
        .text("menu:extensions", "Extensions & Userscripts")
        .separator()
        .text("menu:find", "Find in Page...    Ctrl+F")
        .item(
            &MenuItemBuilder::with_id("menu:print", "Print...    Ctrl+P")
                .enabled(has_active_web)
                .build(app)
                .map_err(|e| e.to_string())?,
        )
        .text("menu:devtools", "Developer Tools    F12")
        .text("menu:sleep_all", "Sleep Idle Tabs (Free RAM)")
        .text("menu:fullscreen", "Toggle Fullscreen    F11")
        .separator()
        .text("menu:settings", "Settings    Ctrl+,");

    let menu = builder.build().map_err(|e| e.to_string())?;
    popup_native_menu_at_guarded(&win, state, "chrome", &menu, x, y)
}

pub fn show_shield_menu(
    app: &AppHandle,
    state: &Arc<AppState>,
    x: f64,
    y: f64,
) -> Result<(), String> {
    if should_suppress_reopen(state, "shield") {
        return Ok(());
    }
    let Some(win) = app.get_window("main") else {
        return Err("Main window not found".into());
    };
    let snap = state.snapshot();
    let cfg = state.settings.read().map(|g| g.clone()).unwrap_or_default();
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
    let is_wl = host
        .as_deref()
        .map(|h| {
            state
                .shield
                .read()
                .map(|sh| sh.is_whitelisted(h))
                .unwrap_or(false)
        })
        .unwrap_or(false);

    let status_lbl = format!(
        "Velo Shield: {}  •  {} blocked ({} on tab)",
        if cfg.shield_enabled { "ON" } else { "OFF" },
        snap.total_blocked,
        tab_blocked
    );

    let mut builder = MenuBuilder::new(app)
        .item(
            &MenuItemBuilder::with_id("shield:status", status_lbl)
                .enabled(false)
                .build(app)
                .map_err(|e| e.to_string())?,
        )
        .separator();

    if let Some(ref h) = host {
        let lbl = if is_wl {
            format!("Resume Shield on {}", h)
        } else {
            format!("Pause Shield on {}", h)
        };
        builder = builder.text("shield:toggle_site", lbl);
    }

    builder = builder
        .text(
            "shield:toggle_master",
            if cfg.shield_enabled {
                "Turn Off Velo Shield Globally"
            } else {
                "Turn On Velo Shield Globally"
            },
        )
        .text(
            "shield:update_lists",
            format!("Update Adblock Filter Lists ({} rules)", total_rules),
        )
        .separator()
        .text("shield:settings", "Privacy & Safe Browsing Settings...");

    let menu = builder.build().map_err(|e| e.to_string())?;
    popup_native_menu_at_guarded(&win, state, "shield", &menu, x, y)
}

pub fn show_downloads_menu(
    app: &AppHandle,
    state: &Arc<AppState>,
    x: f64,
    y: f64,
) -> Result<(), String> {
    if should_suppress_reopen(state, "downloads") {
        return Ok(());
    }
    let Some(win) = app.get_window("main") else {
        return Err("Main window not found".into());
    };
    let items = state.storage.get_downloads().unwrap_or_default();

    let mut builder = MenuBuilder::new(app);
    if items.is_empty() {
        builder = builder.item(
            &MenuItemBuilder::with_id("dl:empty", "No downloads yet")
                .enabled(false)
                .build(app)
                .map_err(|e| e.to_string())?,
        );
    } else {
        for item in items.iter().take(8) {
            let blocked = item.status.contains("blocked");
            let label = if blocked {
                format!("[Blocked] {}", truncate_preview(&item.filename, 36))
            } else {
                format!("{}  ({})", truncate_preview(&item.filename, 36), item.status)
            };
            builder = builder.item(
                &MenuItemBuilder::with_id(format!("dl:open:{}", item.id), label)
                    .enabled(!blocked)
                    .build(app)
                    .map_err(|e| e.to_string())?,
            );
        }
    }

    builder = builder
        .separator()
        .item(
            &MenuItemBuilder::with_id("dl:clear_all", "Clear Downloads List")
                .enabled(!items.is_empty())
                .build(app)
                .map_err(|e| e.to_string())?,
        )
        .text("dl:open_folder", "Open Downloads Folder")
        .text("dl:show_all", "Show All Downloads (velo://downloads)");

    let menu = builder.build().map_err(|e| e.to_string())?;
    popup_native_menu_at_guarded(&win, state, "downloads", &menu, x, y)
}

pub fn show_flow_menu(
    app: &AppHandle,
    state: &Arc<AppState>,
    x: f64,
    y: f64,
) -> Result<(), String> {
    if should_suppress_reopen(state, "flow") {
        return Ok(());
    }
    let Some(win) = app.get_window("main") else {
        return Err("Main window not found".into());
    };
    let snap = state.snapshot();
    let has_active_web = snap
        .active_tab_id
        .as_deref()
        .and_then(|aid| snap.tabs.iter().find(|t| t.id == aid))
        .map(|t| !omnibox::is_internal_url(&t.url))
        .unwrap_or(false);
    let flow_items = state.storage.get_flow_items(6).unwrap_or_default();

    let mut builder = MenuBuilder::new(app)
        .item(
            &MenuItemBuilder::with_id("flow:send_tab", "Send Current Tab to Velo Flow")
                .enabled(has_active_web)
                .build(app)
                .map_err(|e| e.to_string())?,
        )
        .text("flow:open_page", "Open Velo Flow (Pair Phone / Files / Notes)...");

    if !flow_items.is_empty() {
        builder = builder.separator();
        for it in flow_items {
            let preview = if let Some(ref t) = it.title.as_ref().filter(|x| !x.trim().is_empty()) {
                truncate_preview(t, 34)
            } else if let Some(ref fnm) = it.file_name.as_ref().filter(|x| !x.trim().is_empty()) {
                truncate_preview(fnm, 34)
            } else {
                truncate_preview(&it.content, 34)
            };
            let prefix = match it.kind.as_str() {
                "link" => "Open: ",
                "file" | "image" => "File: ",
                _ => "Note: ",
            };
            builder = builder.text(format!("flow:item:{}", it.id), format!("{}{}", prefix, preview));
        }
    }

    let menu = builder.build().map_err(|e| e.to_string())?;
    popup_native_menu_at_guarded(&win, state, "flow", &menu, x, y)
}

pub fn show_extensions_menu(
    app: &AppHandle,
    state: &Arc<AppState>,
    x: f64,
    y: f64,
) -> Result<(), String> {
    if should_suppress_reopen(state, "extensions") {
        return Ok(());
    }
    let Some(win) = app.get_window("main") else {
        return Err("Main window not found".into());
    };
    let scripts = state
        .userscripts_cache
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();

    let mut builder = MenuBuilder::new(app);
    if scripts.is_empty() {
        builder = builder.item(
            &MenuItemBuilder::with_id("ext:none", "No extensions installed")
                .enabled(false)
                .build(app)
                .map_err(|e| e.to_string())?,
        );
    } else {
        for sc in scripts.iter().take(16) {
            let status = if sc.enabled { "ON " } else { "OFF" };
            let label = format!("[{}]  {}", status, truncate_preview(&sc.name, 36));
            builder = builder.text(format!("ext:toggle:{}", sc.id), label);
        }
    }

    builder = builder
        .separator()
        .text("ext:manage", "Manage Extensions (velo://extensions)")
        .text("ext:webstore", "Browse Chrome Web Store");

    let menu = builder.build().map_err(|e| e.to_string())?;
    popup_native_menu_at_guarded(&win, state, "extensions", &menu, x, y)
}

pub fn show_single_extension_menu(
    app: &AppHandle,
    state: &Arc<AppState>,
    ext_id: &str,
    x: f64,
    y: f64,
) -> Result<(), String> {
    let menu_key = format!("ext:{}", ext_id);
    if should_suppress_reopen(state, &menu_key) {
        return Ok(());
    }
    let Some(win) = app.get_window("main") else {
        return Err("Main window not found".into());
    };
    let scripts = state
        .userscripts_cache
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();
    let Some(sc) = scripts.into_iter().find(|x| x.id == ext_id) else {
        return Err("Extension not found".into());
    };

    let lower = sc.name.to_ascii_lowercase();
    let is_adblocker = sc.id.starts_with("ext-adblock-")
        || lower.contains("ublock")
        || lower.contains("adblock");

    let snap = state.snapshot();
    let active_tab = snap
        .active_tab_id
        .as_deref()
        .and_then(|aid| snap.tabs.iter().find(|t| t.id == aid));
    let host = active_tab
        .filter(|t| !omnibox::is_internal_url(&t.url))
        .and_then(|t| extract_host(&t.url));

    let mut builder = MenuBuilder::new(app).item(
        &MenuItemBuilder::with_id(
            "ext:hdr",
            format!(
                "{}  •  {}",
                truncate_preview(&sc.name, 32),
                if sc.enabled { "Active" } else { "Paused" }
            ),
        )
        .enabled(false)
        .build(app)
        .map_err(|e| e.to_string())?,
    );

    if is_adblocker {
        let total_rules = state
            .shield
            .read()
            .map(|sh| sh.total_rules_count())
            .unwrap_or(0);
        let tab_blocked = active_tab.map(|t| t.blocked_count).unwrap_or(0);
        builder = builder
            .item(
                &MenuItemBuilder::with_id(
                    "ext:adstats",
                    format!(
                        "{} blocked this session ({} on tab) • {} rules",
                        snap.total_blocked, tab_blocked, total_rules
                    ),
                )
                .enabled(false)
                .build(app)
                .map_err(|e| e.to_string())?,
            )
            .separator();

        if let Some(ref h) = host {
            let is_wl = state
                .shield
                .read()
                .map(|sh| sh.is_whitelisted(h))
                .unwrap_or(false);
            builder = builder.text(
                "shield:toggle_site",
                if is_wl {
                    format!("Resume Blocking on {}", h)
                } else {
                    format!("Pause Blocking on {}", h)
                },
            );
        }
        builder = builder
            .text(
                format!("ext:toggle:{}", sc.id),
                if sc.enabled {
                    "Turn Off Extension"
                } else {
                    "Turn On Extension"
                },
            )
            .text("shield:update_lists", "Update Filter Lists Now")
            .separator()
            .text("ext:manage", "Manage Extensions (velo://extensions)");
    } else {
        builder = builder
            .separator()
            .text(
                format!("ext:toggle:{}", sc.id),
                if sc.enabled {
                    "Disable Extension"
                } else {
                    "Enable Extension"
                },
            )
            .text("ext:reload_tab", "Reload Current Tab")
            .separator()
            .text("ext:manage", "Manage Extensions (velo://extensions)");
        if !sc.built_in {
            builder = builder.text(format!("ext:remove:{}", sc.id), "Uninstall Extension");
        }
    }

    let menu = builder.build().map_err(|e| e.to_string())?;
    popup_native_menu_at_guarded(&win, state, &menu_key, &menu, x, y)
}

pub fn show_page_context_menu(
    app: &AppHandle,
    state: &Arc<AppState>,
    ctx: PageContextMenuData,
) -> Result<(), String> {
    let Some(win) = app.get_window("main") else {
        return Err("Main window not found".into());
    };

    let (can_back, can_fwd) = state
        .tabs
        .read()
        .ok()
        .and_then(|tabs| tabs.iter().find(|t| t.id == ctx.tab_id).map(|t| (t.can_go_back, t.can_go_forward)))
        .unwrap_or((false, false));

    let has_sel = !ctx.selection.trim().is_empty();
    let has_link = !ctx.link_url.trim().is_empty();
    let sel_preview = truncate_preview(&ctx.selection, 26);

    if let Ok(mut guard) = state.last_context_menu.write() {
        *guard = Some(ctx);
    }

    let mut builder = MenuBuilder::new(app);

    if has_sel {
        builder = builder
            .text(
                "pctx:gemini_ask_sel",
                format!("Ask Gemini about \"{}\"", sel_preview),
            )
            .text(
                "pctx:gemini_explain_sel",
                format!("Explain \"{}\" with Gemini", sel_preview),
            )
            .text("pctx:gemini_summarize_sel", "Summarize Selection in Gemini")
            .text("pctx:copy_sel", "Copy")
            .separator();
    }

    builder = builder
        .text("pctx:gemini_read_page", "Read Page in Gemini")
        .text("pctx:gemini_summarize_page", "Summarize Page in Gemini");

    if has_link {
        builder = builder
            .separator()
            .text("pctx:open_link_tab", "Open Link in New Tab")
            .text("pctx:open_link_incog", "Open Link in Incognito Tab")
            .text("pctx:copy_link", "Copy Link Address");
    }

    builder = builder
        .separator()
        .item(
            &MenuItemBuilder::with_id("pctx:back", "Back")
                .enabled(can_back)
                .build(app)
                .map_err(|e| e.to_string())?,
        )
        .item(
            &MenuItemBuilder::with_id("pctx:forward", "Forward")
                .enabled(can_fwd)
                .build(app)
                .map_err(|e| e.to_string())?,
        )
        .text("pctx:reload", "Reload")
        .separator()
        .text("pctx:send_flow", "Send Page to Velo Flow")
        .text("pctx:inspect", "Inspect Element");

    let menu = builder.build().map_err(|e| e.to_string())?;
    win.popup_menu(&menu).map_err(|e| e.to_string())
}

pub fn handle_menu_event(app: &AppHandle, state: &Arc<AppState>, id: &str) {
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
                let _ = browser::create_tab(&app_c, &state_c, Some("velo://downloads".into()), false, true, None);
            }
            "menu:passwords" => {
                let _ = browser::create_tab(&app_c, &state_c, Some("velo://passwords".into()), false, true, None);
            }
            "menu:extensions" => {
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
            "shield:toggle_master" => {
                let next_enabled = {
                    let mut cfg = state_c.settings.write().unwrap();
                    cfg.shield_enabled = !cfg.shield_enabled;
                    let _ = state_c.storage.save_settings(&cfg);
                    let _ = app_c.emit_to("chrome", "settings:updated", &*cfg);
                    cfg.shield_enabled
                };
                toast(if next_enabled {
                    "Velo Shield enabled"
                } else {
                    "Velo Shield paused"
                });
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
                        let _ = crate::commands::reload_tab_core(&app_c, &state_c, &t.id);
                        toast(&format!(
                            "Shield {} for {}",
                            if !currently_wl { "paused" } else { "resumed" },
                            h
                        ));
                    }
                }
            }
            "shield:update_lists" => {
                toast("Updating Velo Shield filter lists...");
                match crate::shield::fetch_live_adblock_lists().await {
                    Ok(domains) => {
                        if let Ok(ts) = state_c.storage.replace_shield_feed_domains(&domains) {
                            let count = if let Ok(mut sh) = state_c.shield.write() {
                                sh.load_feed_domains(domains, ts);
                                sh.total_rules_count()
                            } else {
                                0
                            };
                            toast(&format!("Velo Shield updated ({} rules active)", count));
                        }
                    }
                    Err(e) => toast(&format!("Shield update failed: {}", e)),
                }
            }
            "dl:clear_all" => {
                if state_c.storage.clear_downloads().is_ok() {
                    let _ = app_c.emit_to("chrome", "downloads:updated", serde_json::Value::Null);
                    toast("Downloads list cleared");
                }
            }
            "dl:open_folder" => {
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
                    if state_c.flow.state.create_text_item(t.url, title, dev, false).is_ok() {
                        toast("Active tab sent to Velo Flow");
                    }
                }
            }
            "pctx:gemini_ask_sel"
            | "pctx:gemini_explain_sel"
            | "pctx:gemini_summarize_sel"
            | "pctx:gemini_read_page"
            | "pctx:gemini_summarize_page" => {
                let ctx = state_c
                    .last_context_menu
                    .read()
                    .ok()
                    .and_then(|g| g.clone());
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
                            "(function(){{ const t={}; if(navigator.clipboard) navigator.clipboard.writeText(t).catch(()=>{{}}); }})();",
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
                    let title = if ctx.page_title.is_empty() {
                        None
                    } else {
                        Some(ctx.page_title)
                    };
                    if state_c.flow.state.create_text_item(ctx.page_url, title, dev, false).is_ok() {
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
            "ext:manage" => {
                let _ = browser::create_tab(&app_c, &state_c, Some("velo://extensions".into()), false, true, None);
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
                if let Some(eid) = id_str.strip_prefix("ext:toggle:") {
                    let current = state_c
                        .userscripts_cache
                        .read()
                        .ok()
                        .and_then(|list| list.iter().find(|x| x.id == eid).map(|x| (x.name.clone(), x.enabled)));
                    if let Some((name, was_enabled)) = current {
                        let next_state = !was_enabled;
                        if state_c.storage.toggle_userscript(eid, next_state).is_ok() {
                            state_c.refresh_userscripts_cache();
                            if eid.starts_with("ext-adblock-") {
                                if let Ok(mut cfg) = state_c.settings.write() {
                                    cfg.shield_enabled = next_state;
                                    let _ = state_c.storage.save_settings(&cfg);
                                    let _ = app_c.emit_to("chrome", "settings:updated", &*cfg);
                                }
                            }
                            let _ = app_c.emit_to("chrome", "extensions:updated", true);
                            if let Some(t) = active_tab {
                                let _ = crate::commands::reload_tab_core(&app_c, &state_c, &t.id);
                            }
                            toast(&format!(
                                "{} {}",
                                name,
                                if next_state { "enabled" } else { "disabled" }
                            ));
                        }
                    }
                } else if let Some(eid) = id_str.strip_prefix("ext:remove:") {
                    if state_c.storage.delete_userscript(eid).is_ok() {
                        state_c.refresh_userscripts_cache();
                        let _ = app_c.emit_to("chrome", "extensions:updated", true);
                        toast("Extension uninstalled");
                    }
                } else if let Some(dl_id) = id_str.strip_prefix("dl:open:") {
                    if let Ok(list) = state_c.storage.get_downloads() {
                        if let Some(item) = list.into_iter().find(|d| d.id == dl_id) {
                            let _ = crate::commands::open_path_core(&state_c, &item.path, false);
                        }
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
                }
            }
        }
    });
}

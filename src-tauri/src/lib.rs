pub mod browser;
pub mod commands;
pub mod default_browser;
pub mod flow;
pub mod menus;
pub mod models;
pub mod omnibox;
pub mod safebrowsing;
pub mod shield;
pub mod storage;
pub mod vault;

use crate::browser::AppState;
use crate::storage::Storage;
use std::sync::Arc;
use tauri::webview::WebviewBuilder;
use tauri::window::WindowBuilder;
use tauri::{Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WindowEvent};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let data_dir = Storage::default_data_dir();
    let storage = Arc::new(Storage::open_in_dir(data_dir).expect("Failed to initialize Luma DB"));
    let app_state = AppState::new(storage);

    let startup_cli_urls =
        default_browser::extract_cli_urls(&std::env::args().collect::<Vec<String>>());

    let builder = tauri::Builder::default();
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
        if let Some(win) = app.get_window("main") {
            let _ = win.unminimize();
            let _ = win.show();
            let _ = win.set_focus();
        }
        let urls = default_browser::extract_cli_urls(&args);
        if !urls.is_empty() {
            let state = app.state::<Arc<AppState>>().inner().clone();
            let app_c = app.clone();
            tauri::async_runtime::spawn(async move {
                for url in urls {
                    let _ = browser::create_tab(&app_c, &state, Some(url), false, true, None);
                }
            });
        }
    }));

    builder
        .manage(app_state.clone())
        .invoke_handler(tauri::generate_handler![
            commands::get_browser_state,
            commands::set_layout_insets,
            commands::get_system_stats,
            commands::create_tab,
            commands::activate_tab,
            commands::navigate_tab,
            commands::close_tab,
            commands::close_other_tabs,
            commands::close_tabs_to_right,
            commands::duplicate_tab,
            commands::reopen_closed_tab,
            commands::reorder_tab,
            commands::toggle_pin_tab,
            commands::toggle_mute_tab,
            commands::sleep_tab,
            commands::sleep_all_background_tabs,
            commands::go_back,
            commands::go_forward,
            commands::reload_tab,
            commands::stop_tab,
            commands::set_tab_zoom,
            commands::find_in_tab,
            commands::print_tab,
            commands::toggle_devtools,
            commands::create_tab_group,
            commands::update_tab_group,
            commands::delete_tab_group,
            commands::assign_tab_group,
            commands::get_omnibox_suggestions,
            commands::get_settings,
            commands::update_settings,
            commands::reset_settings,
            commands::get_history,
            commands::delete_history_entry,
            commands::clear_browsing_data,
            commands::get_bookmarks,
            commands::add_bookmark,
            commands::update_bookmark,
            commands::delete_bookmark,
            commands::delete_bookmark_by_url,
            commands::import_bookmarks_html,
            commands::export_bookmarks_html,
            commands::get_downloads,
            commands::clear_downloads,
            commands::open_path,
            commands::open_or_redownload,
            commands::get_userscripts,
            commands::save_userscript,
            commands::toggle_userscript,
            commands::delete_userscript,
            commands::get_flow_status,
            commands::reset_flow_cloud_key,
            commands::get_flow_items,
            commands::send_flow_text,
            commands::send_flow_file_base64,
            commands::begin_flow_file_upload,
            commands::append_flow_file_chunk,
            commands::finish_flow_file_upload,
            commands::cancel_flow_file_upload,
            commands::download_flow_item,
            commands::get_flow_file_data_url,
            commands::toggle_pin_flow_item,
            commands::delete_flow_item,
            commands::clear_flow_items,
            commands::window_minimize,
            commands::window_toggle_maximize,
            commands::window_start_drag,
            commands::window_toggle_fullscreen,
            commands::window_close,
            commands::get_logins,
            commands::save_login,
            commands::delete_login,
            commands::import_chrome_passwords_csv,
            commands::export_logins_csv,
            commands::autofill_login_in_tab,
            commands::import_chrome_local_data,
            commands::import_chrome_bookmarks_json,
            commands::install_userscript_from_url,
            commands::audit_saved_logins,
            commands::get_safe_browsing_status,
            commands::refresh_safe_browsing_feeds,
            commands::bypass_safe_browsing_once,
            commands::focus_chrome_ui,
            commands::set_search_bar_focused,
            commands::ensure_gemini_panel,
            commands::reload_gemini_panel,
            commands::install_chrome_webstore_extension,
            commands::clear_bookmarks_folder,
            commands::send_active_page_to_gemini,
            commands::show_chrome_menu,
            commands::show_site_security_menu,
            commands::show_downloads_menu,
            commands::show_flow_menu,
            commands::show_extensions_menu,
            commands::show_single_extension_menu,
            commands::open_ublock_popup,
            commands::close_ublock_popup,
            commands::get_ublock_popup_state,
            commands::set_site_filter_mode,
            commands::toggle_ublock_global,
            commands::open_internal_from_popup,
            commands::reload_active_tab_from_popup,
            commands::update_native_ublock_lite,
            commands::open_ublock_dashboard,
            commands::get_cached_favicons,
            commands::get_menu_payload,
            commands::execute_menu_action,
            commands::resize_floating_menu,
            commands::close_floating_menu,
            commands::show_tab_context_menu,
            commands::set_gemini_panel_open,
            commands::toggle_gemini_docked,
            commands::set_gemini_width,
            commands::open_gemini_in_tab,
            commands::get_gemini_bar_state,
            commands::get_default_browser_status,
            commands::set_as_default_browser,
            commands::set_flow_cloud_relay,
            commands::show_omnibox_popup,
            commands::close_omnibox_popup,
            commands::pick_omnibox_suggestion,
            commands::get_google_accounts,
            commands::show_google_account_menu,
            commands::cancel_download,
            commands::force_close_app,
        ])
        .on_menu_event(|app, event| {
            let state = app.state::<Arc<AppState>>().inner().clone();
            menus::handle_menu_event(app, &state, event.id().as_ref());
        })
        .setup(move |app| {
            let state = app.state::<Arc<AppState>>().inner().clone();
            let settings = state.settings.read().map(|g| g.clone()).unwrap_or_default();

            let saved_bounds = state.storage.load_window_bounds();
            let win = WindowBuilder::new(app, "main")
                .title("Luma")
                .inner_size(1340.0, 860.0)
                .min_inner_size(760.0, 500.0)
                .decorations(settings.use_system_titlebar)
                .visible(false)
                .build()?;

            let mut restored_bounds = false;
            if let Some(ref sb) = saved_bounds {
                if let Ok(monitors) = win.available_monitors() {
                    let find_mon_for_rect = |x: i32, y: i32, w: u32, _h: u32| {
                        let cx = x as i64 + (w as i64 / 2);
                        let cy = y as i64 + 40;
                        monitors.iter().find(|m| {
                            let mp = m.position();
                            let ms = m.size();
                            cx >= mp.x as i64
                                && cx < mp.x as i64 + ms.width as i64
                                && cy >= mp.y as i64
                                && cy < mp.y as i64 + ms.height as i64
                        })
                    };

                    let target_mon = find_mon_for_rect(sb.x, sb.y, sb.width, sb.height).or_else(|| {
                        sb.monitor_name.as_deref().and_then(|name| {
                            monitors
                                .iter()
                                .find(|m| m.name().map(|n| n.as_str()) == Some(name))
                        })
                    });

                    if let Some(mon) = target_mon {
                        let mp = mon.position();
                        let ms = mon.size();
                        let sf = mon.scale_factor().max(0.5);
                        let min_w = (760.0 * sf).round() as u32;
                        let min_h = (500.0 * sf).round() as u32;
                        let w = sb.width.clamp(min_w, ms.width.max(min_w));
                        let h = sb.height.clamp(min_h, ms.height.max(min_h));

                        // Keep titlebar reachable inside the target monitor
                        let min_x = mp.x - (w as i32 / 2);
                        let max_x = mp.x + ms.width as i32 - 140;
                        let min_y = mp.y;
                        let max_y = mp.y + ms.height as i32 - 80;
                        let (rx, ry) = if find_mon_for_rect(sb.x, sb.y, w, h).is_some() {
                            (sb.x.clamp(min_x, max_x.max(min_x)), sb.y.clamp(min_y, max_y.max(min_y)))
                        } else {
                            (
                                mp.x + ((ms.width.saturating_sub(w)) / 2) as i32,
                                mp.y + ((ms.height.saturating_sub(h)) / 2) as i32,
                            )
                        };

                        // Set position -> size -> position to handle mixed-DPI monitor transitions cleanly
                        let _ = win.set_position(PhysicalPosition::new(rx, ry));
                        let _ = win.set_size(PhysicalSize::new(w, h));
                        let _ = win.set_position(PhysicalPosition::new(rx, ry));

                        if let Ok(mut guard) = state.last_normal_window_bounds.write() {
                            *guard = Some(crate::storage::SavedWindowBounds {
                                x: rx,
                                y: ry,
                                width: w,
                                height: h,
                                maximized: false,
                                monitor_name: mon.name().cloned(),
                            });
                        }
                        if sb.maximized {
                            let _ = win.maximize();
                        }
                        restored_bounds = true;
                    }
                }
            }
            if !restored_bounds {
                let _ = win.center();
            }

            let chrome_size = win
                .inner_size()
                .ok()
                .map(|phys| PhysicalSize::new(phys.width.max(320), phys.height.max(240)))
                .unwrap_or_else(|| PhysicalSize::new(1340, 860));

            let _chrome = win.add_child(
                WebviewBuilder::new("chrome", WebviewUrl::App("index.html".into())),
                PhysicalPosition::new(0i32, 0i32),
                chrome_size,
            )?;

            let _ = win.show();
            browser::sync_layout(&app.handle(), &state);

            // Re-sync layout shortly after showing so mixed-DPI / maximized monitor transitions settle cleanly
            {
                let h_post = app.handle().clone();
                let s_post = state.clone();
                tauri::async_runtime::spawn(async move {
                    for delay_ms in [120u64, 400u64] {
                        tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                        if let Ok(mut cache) = s_post.last_layout_rects.write() {
                            cache.clear();
                        }
                        browser::sync_layout(&h_post, &s_post);
                    }
                });
            }

            let handle_for_win = app.handle().clone();
            let state_for_win = state.clone();
            let last_win_focused = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
            win.on_window_event(move |event| match event {
                WindowEvent::Focused(focused) => {
                    let prev = last_win_focused.swap(*focused, std::sync::atomic::Ordering::SeqCst);
                    if prev == *focused {
                        return;
                    }
                    if !focused {
                        browser::close_omnibox_popup(&handle_for_win);
                        let _ = handle_for_win.emit_to("chrome", "window:focus_changed", false);
                    } else {
                        // Do NOT call chrome_wv.set_focus() here: on Windows/wry, MoveFocus from
                        // WindowEvent::Focused(true) re-raises Focused(true) in a ~140 Hz loop.
                        let _ = handle_for_win.emit_to("chrome", "window:focus_changed", true);
                    }
                }
                WindowEvent::Moved(_) => {
                    browser::close_omnibox_popup(&handle_for_win);
                    browser::sync_layout(&handle_for_win, &state_for_win);
                    browser::update_cached_normal_window_bounds(&handle_for_win, &state_for_win);
                }
                WindowEvent::Resized(size) => {
                    if size.width < 100 || size.height < 100 {
                        // Clear cached rects on minimize so restoring the window always re-applies
                        // bounds, visibility, and z-order to both chrome and the active tab.
                        if let Ok(mut cache) = state_for_win.last_layout_rects.write() {
                            cache.clear();
                        }
                        browser::close_ublock_popup(&handle_for_win, &state_for_win);
                        menus::close_floating_menu(&handle_for_win, &state_for_win);
                        if let Some(sheet) = handle_for_win.get_window("gemini-sheet") {
                            let _ = sheet.hide();
                        }
                    } else {
                        browser::sync_layout(&handle_for_win, &state_for_win);
                        browser::update_cached_normal_window_bounds(&handle_for_win, &state_for_win);
                    }
                }
                WindowEvent::ScaleFactorChanged { .. } => {
                    if let Ok(mut cache) = state_for_win.last_layout_rects.write() {
                        cache.clear();
                    }
                    browser::sync_layout(&handle_for_win, &state_for_win);
                }
                WindowEvent::CloseRequested { api, .. } => {
                    let active_dl_count = state_for_win
                        .active_downloads
                        .read()
                        .map(|m| m.len())
                        .unwrap_or(0);
                    let rescuing_count = state_for_win
                        .rescuing_downloads
                        .read()
                        .map(|s| s.len())
                        .unwrap_or(0);
                    let total_busy_dl = active_dl_count.max(rescuing_count);
                    if total_busy_dl > 0 && !state_for_win.force_exiting.load(std::sync::atomic::Ordering::SeqCst) {
                        api.prevent_close();
                        browser::close_omnibox_popup(&handle_for_win);
                        menus::close_floating_menu(&handle_for_win, &state_for_win);
                        browser::close_ublock_popup(&handle_for_win, &state_for_win);
                        let _ = handle_for_win.emit_to(
                            "chrome",
                            "app:confirm_close_downloading",
                            serde_json::json!({ "count": total_busy_dl }),
                        );
                        return;
                    }
                    browser::detach_remaining_win_downloads_on_exit();
                    browser::close_omnibox_popup(&handle_for_win);
                    if let Some(o) = handle_for_win.get_webview_window("luma-omnibox") {
                        let _ = o.close();
                    }
                    if let Some(pop) = handle_for_win.get_webview_window("ext-popup") {
                        let _ = pop.close();
                    }
                    if let Some(m) = handle_for_win.get_webview_window("luma-menu") {
                        let _ = m.close();
                    }
                    if let Some(sheet) = handle_for_win.get_window("gemini-sheet") {
                        let _ = sheet.close();
                    }
                    browser::save_current_window_bounds(&handle_for_win, &state_for_win);
                    state_for_win.persist_session_sync();
                    handle_for_win.exit(0);
                }
                _ => {}
            });

            // Pre-warm the lightweight floating menu window off the main thread for <5ms right-click/dropdown open
            let h_menu = app.handle().clone();
            let s_menu = state.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(650));
                menus::prewarm_floating_menu(&h_menu, &s_menu);
            });

            let handle_for_flow = app.handle().clone();
            let state_for_flow = state.clone();
            state.flow.state.set_event_callback(Arc::new(move |msg, auto_open| {
                let _ = handle_for_flow.emit_to("chrome", "flow:updated", &msg);
                if let Some(url) = auto_open {
                    let is_safe_remote = browser::is_allowed_web_navigation_url(&url)
                        && !url.eq_ignore_ascii_case("about:blank")
                        && crate::shield::extract_host(&url)
                            .map(|host| !crate::shield::is_local_or_lan_host(&host))
                            .unwrap_or(false)
                        && state_for_flow
                            .safe_browsing
                            .read()
                            .ok()
                            .and_then(|sb| sb.check_url(&url))
                            .is_none();
                    if is_safe_remote {
                        let h = handle_for_flow.clone();
                        let s = state_for_flow.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = browser::create_tab(&h, &s, Some(url), false, true, None);
                        });
                    }
                }
            }));

            if settings.flow_enabled && !settings.flow_remote_relay_url.trim().is_empty() {
                let flow_mgr = state.flow.clone();
                let relay_url = settings.flow_remote_relay_url.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = flow_mgr.configure_cloud_relay(relay_url).await;
                });
            }

            let handle_for_mem = app.handle().clone();
            let state_for_mem = state.clone();
            tauri::async_runtime::spawn(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
                loop {
                    interval.tick().await;
                    browser::run_memory_saver_sweep(&handle_for_mem, &state_for_mem);
                }
            });

            if settings.safe_browsing_enabled {
                let state_for_sb = state.clone();
                tauri::async_runtime::spawn(async move {
                    let needs_refresh = state_for_sb
                        .safe_browsing
                        .read()
                        .map(|sb| {
                            let (m, p) = sb.counts();
                            let age = chrono::Utc::now().timestamp() - sb.last_updated;
                            (m + p) < 50 || age > 43_200
                        })
                        .unwrap_or(true);
                    if needs_refresh {
                        if let Ok(entries) = safebrowsing::fetch_live_threat_feeds().await {
                            if let Ok(ts) = state_for_sb.storage.replace_threat_domains(&entries) {
                                if let Ok(mut sb) = state_for_sb.safe_browsing.write() {
                                    sb.load_entries(entries, ts);
                                }
                            }
                        }
                    }
                });
            }

            // On Windows, auto-upgrade existing uBlock Origin Lite installs to the real native WebView2 MV3 CRX
            #[cfg(target_os = "windows")]
            {
                let has_ubol_entry = state
                    .userscripts_cache
                    .read()
                    .ok()
                    .map(|list| list.iter().any(|sc| sc.id == browser::UBOL_EXT_KEY))
                    .unwrap_or(false);
                if has_ubol_entry && !browser::is_native_ubol_installed(&state) {
                    let app_u = app.handle().clone();
                    let state_u = state.clone();
                    tauri::async_runtime::spawn(async move {
                        if let Ok(ver) = commands::download_and_unpack_native_ubol(&state_u.storage.data_dir).await {
                            let enabled = browser::is_ubol_enabled_in_luma(&state_u);
                            let ubo_ext = models::Userscript {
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
                            let _ = state_u.storage.save_userscript(&ubo_ext);
                            state_u.refresh_userscripts_cache();
                            let active_id = state_u.active_tab_id.read().ok().and_then(|g| g.clone());
                            let _ = browser::sync_native_ubol_profile(&app_u, &state_u, false, true, active_id);
                            let _ = app_u.emit_to("chrome", "extensions:updated", true);
                            browser::emit_ublock_popup_state_if_visible(&app_u, &state_u);
                            let _ = app_u.emit_to(
                                "chrome",
                                "ui:toast",
                                format!("Upgraded uBlock Origin Lite to native WebView2 engine (v{})", ver),
                            );
                        }
                    });
                }
            }

            // Silently ensure Luma is registered in HKCU/desktop entry so Windows Default Apps sees it
            std::thread::spawn(|| {
                let _ = default_browser::ensure_registered_current_user();
            });

            let handle_for_init = app.handle().clone();
            let state_for_init = state.clone();
            let init_urls = startup_cli_urls.clone();
            tauri::async_runtime::spawn(async move {
                browser::restore_startup_tabs(&handle_for_init, &state_for_init);
                for url in init_urls {
                    let _ = browser::create_tab(
                        &handle_for_init,
                        &state_for_init,
                        Some(url),
                        false,
                        true,
                        None,
                    );
                }
            });

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Luma browser");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::BrowserSettings;
    use crate::shield::ShieldEngine;
    use tempfile::TempDir;

    fn mk_url(scheme: &str, host: &str, path: &str) -> String {
        format!("{}://{}{}", scheme, host, path)
    }

    #[test]
    fn https_upgrade_and_challenge_url_guards_work() {
        assert_eq!(
            ShieldEngine::maybe_upgrade_https(&mk_url("http", "example.com", "/a"), true),
            mk_url("https", "example.com", "/a")
        );
        assert_eq!(
            ShieldEngine::maybe_upgrade_https(&mk_url("http", "localhost:3000", "/test"), true),
            mk_url("http", "localhost:3000", "/test")
        );
        let lan = format!("192.168.{}:8080", "1.10");
        assert_eq!(
            ShieldEngine::maybe_upgrade_https(&mk_url("http", &lan, "/"), true),
            mk_url("http", &lan, "/")
        );

        let cf_url = mk_url("https", "challenges.cloudflare.com", "/turnstile/v0/api.js");
        let chl_url = mk_url("https", "example.com", "/cdn-cgi/challenge-platform/h/b");
        assert!(crate::shield::is_sensitive_challenge_or_auth_url(&cf_url));
        assert!(crate::shield::is_sensitive_challenge_or_auth_url(&chl_url));
    }

    #[test]
    fn existing_profiles_load_luma_routes_without_renaming_external_links() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().to_path_buf();
        std::fs::File::create(path.join("velo.db")).unwrap();
        let store = Storage::open_in_dir(path.clone()).unwrap();
        assert!(!path.join("luma.db").exists());
        let mut settings = BrowserSettings::default();
        settings.homepage_url = "velo://newtab".into();
        settings.startup_urls = vec!["velo://history".into(), "https://example.org/velo".into()];
        let shortcut = settings.ntp_shortcuts.last_mut().unwrap();
        shortcut.title = "Velo Flow".into();
        shortcut.url = "velo://flow".into();
        store.save_settings(&settings).unwrap();
        let updated = store.load_settings();
        assert_eq!(updated.homepage_url, "luma://newtab");
        assert_eq!(updated.startup_urls, ["luma://history", "https://example.org/velo"]);
        assert_eq!(updated.ntp_shortcuts.last().unwrap().title, "Luma Flow");
        assert_eq!(omnibox::resolve_input("velo://settings", &updated), "luma://settings");
        store.add_bookmark("History", "velo://history", "Local").unwrap();
        assert!(store.get_bookmarks().unwrap().iter().any(|b| b.url == "luma://history"));
        store.delete_bookmark_by_url("luma://history").unwrap();
        assert!(!store.get_bookmarks().unwrap().iter().any(|b| b.url == "luma://history"));
    }

    #[test]
    fn omnibox_resolves_urls_bangs_and_internal_aliases() {
        let settings = BrowserSettings::default();
        assert_eq!(omnibox::resolve_input("chrome://settings", &settings), "luma://settings");
        assert_eq!(
            omnibox::resolve_input("chrome://settings/defaultBrowser", &settings),
            "luma://settings/defaultBrowser"
        );
        assert_eq!(
            omnibox::resolve_input("luma://settings/defaultBrowser", &settings),
            "luma://settings/defaultBrowser"
        );
        assert_eq!(
            omnibox::internal_page_title("luma://settings/defaultBrowser"),
            "Settings — Default browser"
        );
        let cli = default_browser::extract_cli_urls(&[
            "luma.exe".into(),
            "--flag".into(),
            "https://example.com/a".into(),
            "javascript:alert(1)".into(),
            "file:///C:/Windows/win.ini".into(),
            "luma://settings".into(),
            "tauri://localhost".into(),
        ]);
        assert_eq!(cli, vec!["https://example.com/a".to_string()]);
        assert_eq!(omnibox::resolve_input("luma://flow", &settings), "luma://flow");
        assert_eq!(
            omnibox::resolve_input("github.com/rust-lang", &settings),
            mk_url("https", "github.com", "/rust-lang")
        );
        assert_eq!(
            omnibox::resolve_input("localhost:8080/api", &settings),
            mk_url("http", "localhost:8080", "/api")
        );
        assert!(omnibox::resolve_input("!gh tauri v2", &settings).contains("github.com/search"));
        assert!(omnibox::resolve_input("rust borrow checker", &settings).contains("rust+borrow+checker"));
    }

    #[test]
    fn bookmarks_html_export_and_import_roundtrip() {
        let dir = TempDir::new().unwrap();
        let store = Storage::open_in_dir(dir.path().to_path_buf()).unwrap();
        store
            .add_bookmark("Rust Lang", &mk_url("https", "www.rust-lang.org", ""), "Dev")
            .unwrap();
        let all = store.get_bookmarks().unwrap();
        let html = omnibox::export_bookmarks_html(&all);
        assert!(html.contains("Rust Lang"));
        assert!(html.contains("www.rust-lang.org"));

        let dir2 = TempDir::new().unwrap();
        let store2 = Storage::open_in_dir(dir2.path().to_path_buf()).unwrap();
        let imported = store2.import_bookmarks_html(&html).unwrap();
        assert!(imported >= 1);
        let all2 = store2.get_bookmarks().unwrap();
        assert!(all2.iter().any(|b| b.title == "Rust Lang" && b.folder == "Dev"));
    }

    #[test]
    fn storage_history_settings_and_userscripts_work() {
        let dir = TempDir::new().unwrap();
        let store = Storage::open_in_dir(dir.path().to_path_buf()).unwrap();

        let scripts = store.get_userscripts().unwrap();
        assert!(scripts.len() >= 4);

        let test_url = mk_url("https", "example.org", "/docs");
        store.record_visit(&test_url, "Example Docs", None).unwrap();
        store.record_visit(&test_url, "Example Docs Updated", None).unwrap();
        let hist = store.get_history("Example", 10).unwrap();
        assert_eq!(hist.len(), 1);
        assert_eq!(hist[0].visit_count, 2);
        assert_eq!(hist[0].title, "Example Docs Updated");

        let mut s = BrowserSettings::default();
        s.theme = "nord".into();
        s.tab_layout = "vertical".into();
        s.memory_saver_minutes = 15;
        store.save_settings(&s).unwrap();
        let loaded = store.load_settings();
        assert_eq!(loaded.theme, "nord");
        assert_eq!(loaded.tab_layout, "vertical");
        assert_eq!(loaded.memory_saver_minutes, 15);

        let wb = crate::storage::SavedWindowBounds {
            x: -1920,
            y: 40,
            width: 1440,
            height: 900,
            maximized: true,
            monitor_name: Some(r"\\.\DISPLAY2".into()),
        };
        store.save_window_bounds(&wb).unwrap();
        assert_eq!(store.load_window_bounds(), Some(wb));
    }

    #[tokio::test]
    async fn flow_cloud_relay_e2ee_items_and_files_work() {
        let dir = TempDir::new().unwrap();
        let store = Arc::new(Storage::open_in_dir(dir.path().to_path_buf()).unwrap());
        let mut settings = BrowserSettings::default();
        settings.flow_remote_relay_url = mk_url("https", "luma-flow-relay.example.workers.dev", "");
        let mgr = crate::flow::FlowManager::new(store.clone(), &settings);

        // 1. Verify Cloud Relay status & QR generation
        let status = mgr.status();
        assert!(status.cloud_active);
        assert!(status.pair_url.starts_with(&mk_url("https", "luma-flow-relay.example.workers.dev", "/#cloud=1&room=")));
        assert!(status.qr_svg.contains("<svg"));

        // 2. Verify URL normalization rejects non-HTTPS
        assert_eq!(
            crate::flow::normalize_cloud_relay_url("luma-flow-relay.example.workers.dev/"),
            mk_url("https", "luma-flow-relay.example.workers.dev", "")
        );
        assert_eq!(
            crate::flow::normalize_cloud_relay_url(&mk_url("http", "insecure.example", "")),
            ""
        );

        // 3. Verify local item creation, pinning, and file storage
        let note = mgr
            .state
            .create_text_item("Hello Cloudflare Flow!".into(), None, "Desktop".into(), false)
            .unwrap();
        assert_eq!(note.kind, "note");
        assert!(store.toggle_pin_flow_item(&note.id).unwrap());
        let saved_items = store.get_flow_items(20).unwrap();
        assert_eq!(saved_items.len(), 1);
        assert!(saved_items[0].pinned);

        let file_item = mgr
            .state
            .save_uploaded_bytes("hello.txt", b"luma flow file payload", "Desktop".into())
            .unwrap();
        assert_eq!(file_item.kind, "file");
        assert!(file_item.file_path.is_some());

        // 4. Verify Cloud E2EE credentials & AES-256-GCM encrypt/decrypt roundtrip
        let creds = store.get_or_create_flow_cloud_creds().unwrap();
        assert!(creds.room.starts_with("vf_"));
        let creds2 = store.get_or_create_flow_cloud_creds().unwrap();
        assert_eq!(creds.room, creds2.room);
        assert_eq!(creds.key_b64url, creds2.key_b64url);
        let wire = crate::flow::e2ee_encrypt_bytes(&creds.key_b64url, b"hello cloudflare flow").unwrap();
        assert_ne!(&wire[..], b"hello cloudflare flow");
        let plain = crate::flow::e2ee_decrypt_bytes(&creds.key_b64url, &wire).unwrap();
        assert_eq!(&plain[..], b"hello cloudflare flow");

        // 5. Verify filename sanitization
        assert_eq!(crate::flow::sanitize_filename("../../evil<svg>.png"), "evil_svg_.png");

        // 6. Verify chunked upload flow (begin -> append -> finish) & unique download path
        let up_id = mgr
            .state
            .begin_file_upload("big_archive.zip", 15, "Desktop".into())
            .unwrap();
        assert_eq!(mgr.state.append_file_upload_chunk(&up_id, b"hello ").unwrap(), 6);
        assert_eq!(mgr.state.append_file_upload_chunk(&up_id, b"luma zip!").unwrap(), 15);
        let chunked_item = mgr.state.finish_file_upload(&up_id).unwrap();
        assert_eq!(chunked_item.kind, "file");
        assert_eq!(chunked_item.file_size, Some(15));
        let stored_bytes = std::fs::read(chunked_item.file_path.as_ref().unwrap()).unwrap();
        assert_eq!(&stored_bytes[..], b"hello luma zip!");

        let dl_dir = dir.path().join("dl_test");
        std::fs::create_dir_all(&dl_dir).unwrap();
        let p1 = crate::flow::unique_download_path(&dl_dir, "report.pdf");
        assert_eq!(p1.file_name().unwrap(), "report.pdf");
        std::fs::write(&p1, b"x").unwrap();
        let p2 = crate::flow::unique_download_path(&dl_dir, "report.pdf");
        assert_eq!(p2.file_name().unwrap(), "report (1).pdf");
    }

    #[test]
    fn clear_downloads_preserves_in_progress_items() {
        let dir = TempDir::new().unwrap();
        let store = Storage::open_in_dir(dir.path().to_path_buf()).unwrap();
        let active = crate::models::DownloadItem {
            id: "dl-active".into(),
            filename: "iso.zip".into(),
            url: mk_url("https", "example.org", "/iso.zip"),
            path: "/tmp/iso.zip".into(),
            status: "downloading".into(),
            size_bytes: 0,
            started_at: 100,
            finished_at: None,
        };
        let done = crate::models::DownloadItem {
            id: "dl-done".into(),
            filename: "report.pdf".into(),
            url: mk_url("https", "example.org", "/report.pdf"),
            path: "/tmp/report.pdf".into(),
            status: "completed".into(),
            size_bytes: 1024,
            started_at: 90,
            finished_at: Some(95),
        };
        let canceled = crate::models::DownloadItem {
            id: "dl-canceled".into(),
            filename: "old.bin".into(),
            url: mk_url("https", "example.org", "/old.bin"),
            path: "/tmp/old.bin".into(),
            status: "canceled".into(),
            size_bytes: 0,
            started_at: 80,
            finished_at: Some(85),
        };
        store.upsert_download(&active).unwrap();
        store.upsert_download(&done).unwrap();
        store.upsert_download(&canceled).unwrap();

        store.clear_downloads_except(&["dl-active".to_string()]).unwrap();
        let remaining = store.get_downloads().unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "dl-active");
        assert_eq!(remaining[0].status, "downloading");
    }

    #[test]
    fn logins_csv_and_chrome_bookmarks_json_import_work() {
        let dir = TempDir::new().unwrap();
        let store = Storage::open_in_dir(dir.path().to_path_buf()).unwrap();

        let login_url = mk_url("https", "github.com", "/login");
        let csv = format!(
            "name,url,username,password,note\nGitHub,{},alice@example.org,\"p@ss,word!\",\"2FA, enabled\"\n",
            login_url
        );
        let imported = store.import_logins_csv(&csv).unwrap();
        assert_eq!(imported, 1);

        let logins = store.get_logins("GitHub").unwrap();
        assert_eq!(logins.len(), 1);
        assert_eq!(logins[0].username, "alice@example.org");
        assert_eq!(logins[0].password, "p@ss,word!");
        assert_eq!(logins[0].note, "2FA, enabled");

        let exported = store.export_logins_csv().unwrap();
        assert!(exported.contains("\"p@ss,word!\""));

        let rust_u = mk_url("https", "www.rust-lang.org", "/");
        let crates_u = mk_url("https", "crates.io", "/");
        let bm_json = serde_json::json!({
            "roots": {
                "bookmark_bar": {
                    "children": [
                        { "type": "url", "name": "Rust", "url": rust_u },
                        { "type": "folder", "name": "Dev", "children": [
                            { "type": "url", "name": "Crates", "url": crates_u }
                        ]}
                    ]
                }
            }
        }).to_string();
        let bm_n = store.import_chrome_bookmarks_json(&bm_json).unwrap();
        assert_eq!(bm_n, 2);
        let bms = store.get_bookmarks().unwrap();
        assert!(bms.iter().any(|b| b.title == "Crates" && b.folder == "Dev"));
    }

    #[test]
    fn mv3_url_match_patterns_and_exec_guard_work() {
        assert!(crate::browser::pattern_matches_url(
            "*://*.youtube.com/*",
            &mk_url("https", "www.youtube.com", "/watch?v=123")
        ));
        assert!(crate::browser::pattern_matches_url(
            "*://*.youtube.com/*",
            &mk_url("https", "youtube.com", "/shorts/abc")
        ));
        assert!(!crate::browser::pattern_matches_url(
            "*://*.youtube.com/*",
            &mk_url("https", "github.com", "/example/browser")
        ));
        assert!(crate::commands::is_dangerous_executable(std::path::Path::new("installer.exe")));
        assert!(crate::commands::is_dangerous_executable(std::path::Path::new("script.ps1")));
        assert!(!crate::commands::is_dangerous_executable(std::path::Path::new("photo.png")));
    }

    #[test]
    fn vault_encrypts_passwords_at_rest_and_blocks_phishing_autofill() {
        let dir = TempDir::new().unwrap();
        let store = Storage::open_in_dir(dir.path().to_path_buf()).unwrap();

        let saved = store
            .save_login(&crate::models::SavedLogin {
                id: String::new(),
                name: "GitHub".into(),
                url: mk_url("https", "github.com", "/login"),
                username: "neo@example.org".into(),
                password: "SuperSecret!Password#99".into(),
                note: String::new(),
                created_at: 0,
                updated_at: 0,
            })
            .unwrap();

        // Raw SQLite column MUST be AES-256-GCM encrypted, never plaintext
        let raw_col = store.raw_password_column(&saved.id).unwrap();
        assert!(raw_col.starts_with("enc:v1:"));
        assert!(!raw_col.contains("SuperSecret"));

        // Decrypted read returns exact plaintext
        let loaded = store.get_login_by_id(&saved.id).unwrap().unwrap();
        assert_eq!(loaded.password, "SuperSecret!Password#99");

        // Autofill origin & HTTPS verification
        assert!(crate::vault::verify_autofill_target(
            &mk_url("https", "github.com", "/login"),
            &mk_url("https", "auth.github.com", "/session")
        )
        .is_ok());
        assert!(crate::vault::verify_autofill_target(
            &mk_url("https", "github.com", "/login"),
            &mk_url("https", "github.com.evil.test", "/login")
        )
        .is_err());
        assert!(crate::vault::verify_autofill_target(
            &mk_url("https", "github.com", "/login"),
            &mk_url("http", "github.com", "/login")
        )
        .is_err());

        // HIBP SHA-1 k-anonymity parser test
        let digest = crate::vault::sha1_upper_hex("password");
        assert_eq!(&digest[..5], "5BAA6");
        let sample_range = "1E4C9B93F3F0682250B6CF8331B7EE68FD8:3861493\r\n00000000000000000000000000000000000:0\r\n";
        assert_eq!(
            crate::vault::parse_hibp_range_count(sample_range, &digest[5..]),
            3_861_493
        );
    }

    #[test]
    fn safe_browsing_blocks_malware_phishing_schemes_and_double_extensions() {
        let feed = "# URLHaus sample\n127.0.0.1 evil-dropper.test\n0.0.0.0 bad-payload.org\n";
        let mut entries = crate::safebrowsing::parse_threat_feed_text(feed, "malware", 100);
        entries.push(("steal-login.test".into(), "phishing".into()));
        let mut sb = crate::safebrowsing::SafeBrowsingEngine::new(entries, 12345);

        // Live feed hits
        assert!(sb
            .check_url(&mk_url("https", "sub.evil-dropper.test", "/dl"))
            .is_some());
        assert!(sb
            .check_url(&mk_url("https", "steal-login.test", "/signin"))
            .is_some());
        // Google Safe Browsing test URLs
        assert!(sb
            .check_url(&mk_url("https", "testsafebrowsing.appspot.com", "/s/malware.html"))
            .is_some());
        // Credential-in-URL phishing trap
        let at_trap = format!("{}://google.com@evil.test/login", "https");
        assert!(sb.check_url(&at_trap).is_some());
        // Exploit URI scheme
        assert!(sb.check_url("ms-msdt:/id PCWDiagnostic").is_some());
        // Clean site passes
        assert!(sb.check_url(&mk_url("https", "github.com", "/")).is_none());

        // Download protection: double extension & insecure HTTP .exe
        assert!(sb
            .check_download(&mk_url("https", "cdn.example.org", "/file"), "invoice.pdf.exe")
            .is_some());
        assert!(sb
            .check_download(&mk_url("http", "cdn.example.org", "/setup.exe"), "setup.exe")
            .is_some());
        assert!(sb
            .check_download(&mk_url("https", "cdn.example.org", "/doc.pdf"), "doc.pdf")
            .is_none());

        // One-time bypass works for exact URL
        let test_mal = mk_url("https", "testsafebrowsing.appspot.com", "/s/malware.html");
        sb.allow_bypass_once(&test_mal);
        assert!(sb.check_url(&test_mal).is_none());
    }

    #[test]
    fn bangs_work_solo_and_with_queries_and_ext_id_parses() {
        let settings = BrowserSettings::default();
        assert_eq!(omnibox::resolve_input("!yt", &settings), mk_url("https", "www.youtube.com", "/"));
        assert!(omnibox::resolve_input("!yt lofi beats", &settings).contains("youtube.com/results?search_query=lofi+beats"));
        assert_eq!(omnibox::resolve_input("!gh", &settings), mk_url("https", "github.com", "/"));
        assert_eq!(omnibox::resolve_input("!gm", &settings), mk_url("https", "gemini.google.com", "/app"));

        let cws_url = mk_url("https", "chromewebstore.google.com", "/detail/ublock-origin/cjpalhdlnbpafiamejdnhcphjbkeiagm");
        assert_eq!(
            crate::commands::extract_chrome_extension_id(&cws_url).as_deref(),
            Some("cjpalhdlnbpafiamejdnhcphjbkeiagm")
        );

    }

    #[test]
    fn favicon_cache_persists_per_domain() {
        let dir = TempDir::new().unwrap();
        let store = Storage::open_in_dir(dir.path().to_path_buf()).unwrap();

        store.save_cached_favicon("www.youtube.com", "data:image/png;base64,iVBORw0KGgo=").unwrap();
        let favs = store.get_cached_favicons(&["youtube.com".to_string()]).unwrap();
        assert_eq!(
            favs.get("youtube.com").map(|(u, _)| u.as_str()),
            Some("data:image/png;base64,iVBORw0KGgo=")
        );
    }

    #[tokio::test]
    async fn browser_and_flow_security_guards_hold() {
        assert!(crate::browser::is_allowed_web_navigation_url(&mk_url("https", "www.youtube.com", "/watch?v=123")));
        assert!(crate::browser::is_allowed_web_navigation_url(&mk_url("http", "example.com", "/")));
        assert!(crate::browser::is_allowed_web_navigation_url("about:blank"));
        assert!(!crate::browser::is_allowed_web_navigation_url(&mk_url("tauri", "localhost", "/")));
        assert!(!crate::browser::is_allowed_web_navigation_url(&mk_url("https", "tauri.localhost", "/index.html")));
        assert!(!crate::browser::is_allowed_web_navigation_url(&mk_url("ipc", "localhost", "/")));
        assert!(!crate::browser::is_allowed_web_navigation_url("luma://settings"));
        assert!(!crate::browser::is_allowed_web_navigation_url("file:///C:/Windows/win.ini"));
        assert!(!crate::browser::is_allowed_web_navigation_url("javascript:alert(1)"));
        assert!(!crate::browser::is_allowed_web_navigation_url("ms-msdt:/id"));
        assert!(!crate::browser::is_allowed_web_navigation_url("data:text/html,<script>alert(1)</script>"));

        let cws_ok = mk_url("https", "chromewebstore.google.com", "/detail/ubol/ddkjiahejlhfcafbddmgiahcphecmpfh");
        let cws_http = mk_url("http", "chromewebstore.google.com", "/detail/x");
        let cws_spoof = mk_url("https", "evil.example", "/chromewebstore.google.com/detail/ddkjiahejlhfcafbddmgiahcphecmpfh");
        assert!(crate::browser::is_chrome_web_store_url(&cws_ok));
        assert!(!crate::browser::is_chrome_web_store_url(&cws_http));
        assert!(!crate::browser::is_chrome_web_store_url(&cws_spoof));

        assert!(crate::commands::is_public_https_url(&mk_url("https", "example.org", "/script.user.js")).is_ok());
        assert!(crate::commands::is_public_https_url(&mk_url("http", "example.org", "/script.user.js")).is_err());
        assert!(crate::commands::is_public_https_url(&mk_url("https", "127.0.0.1", "/a.user.js")).is_err());
        assert!(crate::commands::is_public_https_url(&mk_url("https", "192.168.1.1", "/a.user.js")).is_err());
        assert!(crate::commands::is_public_https_url(&mk_url("https", "169.254.169.254", "/meta")).is_err());
        assert!(crate::commands::is_public_https_url(&mk_url("https", "localhost", "/a.user.js")).is_err());

        for ext in ["exe", "lnk", "iso", "jar", "ps1", "hta", "vbs", "appimage"] {
            let p = std::path::PathBuf::from(format!("test.{}", ext));
            assert!(crate::commands::is_dangerous_executable(&p), "expected {} dangerous", ext);
        }
        assert!(!crate::commands::is_dangerous_executable(std::path::Path::new("report.pdf")));

        let settings = BrowserSettings::default();
        // 6. Cloud relay rejects HTTP and malformed URLs
        assert!(crate::flow::normalize_cloud_relay_url(&mk_url("http", "127.0.0.1:47832", "")).is_empty());
        assert!(crate::flow::normalize_cloud_relay_url("not a url :: //").is_empty());

        // 7. Vault autofill fails closed on empty or malformed saved URLs
        assert!(crate::vault::verify_autofill_target("", &mk_url("https", "github.com", "/login")).is_err());
        assert!(crate::vault::verify_autofill_target("not a valid :: url", &mk_url("https", "github.com", "/login")).is_err());

        // 8. Omnibox never passes file:// through as a direct file navigation
        assert!(!omnibox::resolve_input("file:///C:/Windows/win.ini", &settings).starts_with("file://"));

        // 9. Password CSV export neutralizes spreadsheet formula injection in name & note while keeping exact password
        let dir_csv = TempDir::new().unwrap();
        let store_csv = Storage::open_in_dir(dir_csv.path().to_path_buf()).unwrap();
        store_csv
            .save_login(&crate::models::SavedLogin {
                id: String::new(),
                name: "=CMD|' /C calc'!A0".into(),
                url: mk_url("https", "example.com", "/login"),
                username: "alice".into(),
                password: "+ExactPassword=123".into(),
                note: "@SUM(A1:A2)".into(),
                created_at: 0,
                updated_at: 0,
            })
            .unwrap();
        let exported = store_csv.export_logins_csv().unwrap();
        assert!(exported.contains("'=CMD"));
        assert!(exported.contains("'@SUM"));
        assert!(exported.contains("+ExactPassword=123"));

    }

    #[test]
    fn tab_lifecycle_generational_labels_never_collide() {
        let l1 = crate::browser::webview_label_for_tab_gen("abc123", 1);
        let l2 = crate::browser::webview_label_for_tab_gen("abc123", 2);
        assert_ne!(l1, l2);
        assert_eq!(l1, "tab-abc123-g1");
        assert_eq!(l2, "tab-abc123-g2");
    }

    #[test]
    fn tab_lifecycle_reload_watchdog_and_escalation() {
        use crate::browser::{ReloadAction, TabLifecycleTracker};

        let mut lc = TabLifecycleTracker::default();

        // Crashed, sleeping, or missing webviews always recreate immediately.
        assert_eq!(
            lc.plan_reload("t1", Some(1), true, false, true),
            ReloadAction::RecreateImmediately
        );
        assert_eq!(
            lc.plan_reload("t1", Some(1), false, true, true),
            ReloadAction::RecreateImmediately
        );
        assert_eq!(
            lc.plan_reload("t1", Some(1), false, false, false),
            ReloadAction::RecreateImmediately
        );
        assert_eq!(
            lc.plan_reload("t1", None, false, false, true),
            ReloadAction::RecreateImmediately
        );

        // Live tab starts a reload with a watchdog attempt ID.
        let attempt1 = match lc.plan_reload("t1", Some(5), false, false, true) {
            ReloadAction::ReloadWithWatchdog { attempt_id } => attempt_id,
            other => panic!("expected ReloadWithWatchdog, got {:?}", other),
        };

        // If no load progress occurred before timeout, watchdog triggers recovery.
        assert!(lc.should_recover_on_watchdog("t1", attempt1, Some(5), true, true));
        // Watchdog is consumed and does not fire twice.
        assert!(!lc.should_recover_on_watchdog("t1", attempt1, Some(5), true, true));

        // If load progress IS observed, watchdog must NOT recreate the tab.
        let attempt2 = match lc.plan_reload("t1", Some(6), false, false, true) {
            ReloadAction::ReloadWithWatchdog { attempt_id } => attempt_id,
            other => panic!("expected ReloadWithWatchdog, got {:?}", other),
        };
        lc.mark_load_progress("t1", 6);
        assert!(!lc.should_recover_on_watchdog("t1", attempt2, Some(6), true, true));

        // Second Refresh while first reload made zero progress escalates immediately.
        let _attempt3 = match lc.plan_reload("t1", Some(7), false, false, true) {
            ReloadAction::ReloadWithWatchdog { attempt_id } => attempt_id,
            other => panic!("expected ReloadWithWatchdog, got {:?}", other),
        };
        assert_eq!(
            lc.plan_reload("t1", Some(7), false, false, true),
            ReloadAction::RecreateImmediately
        );

        // Stop/cancel prevents watchdog recovery.
        let attempt4 = match lc.plan_reload("t1", Some(8), false, false, true) {
            ReloadAction::ReloadWithWatchdog { attempt_id } => attempt_id,
            other => panic!("expected ReloadWithWatchdog, got {:?}", other),
        };
        lc.cancel_reload("t1");
        assert!(!lc.should_recover_on_watchdog("t1", attempt4, Some(8), true, true));

        // Stale generation or closed tab prevents watchdog recovery.
        let attempt5 = match lc.plan_reload("t1", Some(9), false, false, true) {
            ReloadAction::ReloadWithWatchdog { attempt_id } => attempt_id,
            other => panic!("expected ReloadWithWatchdog, got {:?}", other),
        };
        assert!(!lc.should_recover_on_watchdog("t1", attempt5, Some(10), true, true));

        let attempt6 = match lc.plan_reload("t1", Some(10), false, false, true) {
            ReloadAction::ReloadWithWatchdog { attempt_id } => attempt_id,
            other => panic!("expected ReloadWithWatchdog, got {:?}", other),
        };
        assert!(!lc.should_recover_on_watchdog("t1", attempt6, Some(10), true, false));
    }

    #[test]
    fn tab_lifecycle_gpu_reset_flags_background_tabs_only() {
        use crate::browser::TabLifecycleTracker;

        let mut lc = TabLifecycleTracker::default();
        let live = vec!["t1".to_string(), "t2".to_string(), "t3".to_string()];
        lc.mark_gpu_reset_for_background_tabs(&live, Some("t1"));

        assert!(!lc.take_needs_gpu_repaint("t1"));
        assert!(lc.take_needs_gpu_repaint("t2"));
        assert!(!lc.take_needs_gpu_repaint("t2")); // consumed once
        assert!(lc.take_needs_gpu_repaint("t3"));
    }

    #[test]
    fn omnibox_parse_and_merge_preserves_google_order() {
        use crate::models::{BrowserSettings, OmniboxSuggestion};
        use crate::omnibox::{merge_omnibox_suggestions, parse_suggest_response};

        let settings = BrowserSettings::default();
        let google = settings
            .search_engines
            .iter()
            .find(|e| e.id == "google")
            .expect("default google engine");

        let payload = serde_json::json!([
            "wea",
            ["wea", "weather", "weather tomorrow", "weather nyc"],
            ["", "", "", ""],
            [],
            { "google:suggesttype": ["QUERY", "QUERY", "QUERY", "QUERY"] }
        ]);
        let remote = parse_suggest_response(&payload, "wea", google);
        assert_eq!(remote.len(), 3);
        assert_eq!(remote[0].title, "weather");
        assert_eq!(remote[0].kind, "search");
        assert_eq!(remote[1].title, "weather tomorrow");
        assert_eq!(remote[2].title, "weather nyc");

        // Even with 9 local history items, live remote predictions must not be suppressed.
        let mut local = vec![OmniboxSuggestion {
            kind: "search".into(),
            title: "wea".into(),
            url: "search:wea".into(),
            subtitle: "Google Search".into(),
            tab_id: None,
        }];
        for i in 0..9 {
            local.push(OmniboxSuggestion {
                kind: "history".into(),
                title: format!("Old History {}", i),
                url: format!("hist:{}", i),
                subtitle: format!("History {}", i),
                tab_id: None,
            });
        }
        let merged = merge_omnibox_suggestions(local, remote);
        assert_eq!(merged.len(), 10);
        assert_eq!(merged[0].title, "wea");
        assert_eq!(merged[1].title, "weather");
        assert_eq!(merged[2].title, "weather tomorrow");
        assert_eq!(merged[3].title, "weather nyc");
        assert_eq!(merged[4].kind, "history");
    }
}

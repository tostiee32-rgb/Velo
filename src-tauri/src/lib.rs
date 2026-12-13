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
use tauri::{Emitter, LogicalPosition, LogicalSize, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WindowEvent};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let data_dir = Storage::default_data_dir();
    let storage = Arc::new(Storage::open_in_dir(data_dir).expect("Failed to initialize Velo DB"));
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
            commands::get_shield_whitelist,
            commands::set_shield_whitelist,
            commands::get_userscripts,
            commands::save_userscript,
            commands::toggle_userscript,
            commands::delete_userscript,
            commands::get_flow_status,
            commands::regenerate_flow_code,
            commands::get_flow_items,
            commands::send_flow_text,
            commands::send_flow_file_base64,
            commands::get_flow_file_data_url,
            commands::toggle_pin_flow_item,
            commands::delete_flow_item,
            commands::clear_flow_items,
            commands::revoke_flow_device,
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
            commands::ensure_gemini_panel,
            commands::reload_gemini_panel,
            commands::get_shield_status,
            commands::refresh_shield_lists,
            commands::install_chrome_webstore_extension,
            commands::clear_bookmarks_folder,
            commands::send_active_page_to_gemini,
            commands::show_chrome_menu,
            commands::show_site_security_menu,
            commands::show_shield_menu,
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
            commands::set_flow_bind_ip,
            commands::allow_flow_firewall,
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
            commands::start_flow_anywhere_tunnel,
            commands::stop_flow_anywhere_tunnel,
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
                .title("Velo")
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
                .map(|phys| {
                    let sf = win.scale_factor().unwrap_or(1.0).max(0.5);
                    LogicalSize::new(
                        (phys.width as f64 / sf).max(320.0),
                        (phys.height as f64 / sf).max(240.0),
                    )
                })
                .unwrap_or_else(|| LogicalSize::new(1340.0, 860.0));

            let _chrome = win.add_child(
                WebviewBuilder::new("chrome", WebviewUrl::App("index.html".into())),
                LogicalPosition::new(0.0, 0.0),
                chrome_size,
            )?;

            let _ = win.show();
            browser::sync_layout(&app.handle(), &state);

            let handle_for_win = app.handle().clone();
            let state_for_win = state.clone();
            win.on_window_event(move |event| match event {
                WindowEvent::Moved(_) => {
                    browser::close_omnibox_popup(&handle_for_win);
                    browser::sync_gemini_sheet(&handle_for_win, &state_for_win);
                    browser::update_cached_normal_window_bounds(&handle_for_win, &state_for_win);
                }
                WindowEvent::Resized(size) => {
                    if size.width < 100 || size.height < 100 {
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
                    browser::sync_layout(&handle_for_win, &state_for_win);
                }
                WindowEvent::CloseRequested { api, .. } => {
                    let active_dl_count = state_for_win
                        .active_downloads
                        .read()
                        .map(|m| m.len())
                        .unwrap_or(0);
                    if active_dl_count > 0 && !state_for_win.force_exiting.load(std::sync::atomic::Ordering::SeqCst) {
                        api.prevent_close();
                        browser::close_omnibox_popup(&handle_for_win);
                        menus::close_floating_menu(&handle_for_win, &state_for_win);
                        browser::close_ublock_popup(&handle_for_win, &state_for_win);
                        let _ = handle_for_win.emit_to(
                            "chrome",
                            "app:confirm_close_downloading",
                            serde_json::json!({ "count": active_dl_count }),
                        );
                        return;
                    }
                    browser::close_omnibox_popup(&handle_for_win);
                    if let Some(o) = handle_for_win.get_webview_window("velo-omnibox") {
                        let _ = o.close();
                    }
                    if let Some(pop) = handle_for_win.get_webview_window("ext-popup") {
                        let _ = pop.close();
                    }
                    if let Some(m) = handle_for_win.get_webview_window("velo-menu") {
                        let _ = m.close();
                    }
                    if let Some(sheet) = handle_for_win.get_window("gemini-sheet") {
                        let _ = sheet.close();
                    }
                    browser::save_current_window_bounds(&handle_for_win, &state_for_win);
                    state_for_win.flow.stop_tunnel_sync();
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

            if settings.flow_enabled {
                let flow_mgr = state.flow.clone();
                let port = settings.flow_port;
                let bind_ip = settings.flow_bind_ip.clone();
                let relay_url = settings.flow_remote_relay_url.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = flow_mgr.start(port, bind_ip).await;
                    if !relay_url.trim().is_empty() {
                        let _ = flow_mgr.configure_cloud_relay(relay_url).await;
                    }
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

            if settings.shield_enabled {
                let state_for_sh = state.clone();
                tauri::async_runtime::spawn(async move {
                    let needs_refresh = state_for_sh
                        .shield
                        .read()
                        .map(|sh| {
                            let age = chrono::Utc::now().timestamp() - sh.feed_last_updated;
                            sh.total_rules_count() < 500 || age > 86_400
                        })
                        .unwrap_or(true);
                    if needs_refresh {
                        if let Ok(domains) = shield::fetch_live_adblock_lists().await {
                            if let Ok(ts) = state_for_sh.storage.replace_shield_feed_domains(&domains) {
                                if let Ok(mut sh) = state_for_sh.shield.write() {
                                    sh.load_feed_domains(domains, ts);
                                }
                            }
                        }
                    }
                });
            }

            // Silently ensure Velo is registered in HKCU/desktop entry so Windows Default Apps sees it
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
        .expect("error while running Velo browser");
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
    fn shield_blocks_ads_and_respects_whitelist() {
        let mut shield = ShieldEngine::new(&["ads.custom.test".into()], &["allowed.example.com".into()]);
        assert!(shield.should_block_url(&mk_url("https", "doubleclick.net", "/tag.js"), None));
        let sub_ga = format!("sub.{}", "google-analytics.com");
        assert!(shield.should_block_url(&mk_url("https", &sub_ga, "/pixel"), None));
        assert!(shield.should_block_url(&mk_url("https", "ads.custom.test", "/banner"), None));
        assert!(!shield.should_block_url(&mk_url("https", "github.com", "/repo"), None));
        assert!(!shield.should_block_url(
            &mk_url("https", "doubleclick.net", "/tag.js"),
            Some("allowed.example.com")
        ));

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

        shield.update_rules(&[], &[]);
        assert!(!shield.is_whitelisted("allowed.example.com"));

        // CAPTCHA / challenge URLs must never be blocked and cosmetic script must not wrap fetch
        let cf_url = mk_url("https", "challenges.cloudflare.com", "/turnstile/v0/api.js");
        let chl_url = mk_url("https", "example.com", "/cdn-cgi/challenge-platform/h/b");
        assert!(crate::shield::is_sensitive_challenge_or_auth_url(&cf_url));
        assert!(crate::shield::is_sensitive_challenge_or_auth_url(&chl_url));
        assert!(!shield.should_block_url(&cf_url, None));
        let cosmetic = shield.cosmetic_injection_script();
        assert!(!cosmetic.contains("window.fetch"));
        assert!(!cosmetic.contains("sendBeacon"));
    }

    #[test]
    fn omnibox_resolves_urls_bangs_and_internal_aliases() {
        let settings = BrowserSettings::default();
        assert_eq!(omnibox::resolve_input("chrome://settings", &settings), "velo://settings");
        assert_eq!(
            omnibox::resolve_input("chrome://settings/defaultBrowser", &settings),
            "velo://settings/defaultBrowser"
        );
        assert_eq!(
            omnibox::resolve_input("velo://settings/defaultBrowser", &settings),
            "velo://settings/defaultBrowser"
        );
        assert_eq!(
            omnibox::internal_page_title("velo://settings/defaultBrowser"),
            "Settings — Default browser"
        );
        let cli = default_browser::extract_cli_urls(&[
            "velo.exe".into(),
            "--flag".into(),
            "https://example.com/a".into(),
            "javascript:alert(1)".into(),
            "file:///C:/Windows/win.ini".into(),
            "velo://settings".into(),
            "tauri://localhost".into(),
        ]);
        assert_eq!(cli, vec!["https://example.com/a".to_string()]);
        assert_eq!(omnibox::resolve_input("velo://flow", &settings), "velo://flow");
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
    async fn flow_server_pairing_items_and_upload_work_end_to_end() {
        let dir = TempDir::new().unwrap();
        let store = Arc::new(Storage::open_in_dir(dir.path().to_path_buf()).unwrap());
        let settings = BrowserSettings::default();
        let mgr = crate::flow::FlowManager::new(store.clone(), &settings);
        let port = mgr.start(0, "auto".into()).await.unwrap();

        let base = format!("{}://127.0.0.1:{}", "http", port);
        let client = reqwest::Client::new();

        let ping: serde_json::Value = client
            .get(format!("{}/api/ping", base))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(ping["ok"], true);

        let bad_pair = client
            .post(format!("{}/api/pair", base))
            .json(&serde_json::json!({ "code": "000000", "device_name": "BadPhone" }))
            .send()
            .await
            .unwrap();
        assert_eq!(bad_pair.status(), reqwest::StatusCode::UNAUTHORIZED);

        let valid_code = mgr.state.current_pair_code();
        let pair_resp: serde_json::Value = client
            .post(format!("{}/api/pair", base))
            .json(&serde_json::json!({ "code": valid_code, "device_name": "iPhone Test" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let token = pair_resp["token"].as_str().unwrap().to_string();
        assert!(token.starts_with("vflow_"));

        let created: crate::models::FlowItem = client
            .post(format!("{}/api/items", base))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "content": "Hello from iPhone!" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(created.kind, "note");
        assert_eq!(created.sender_name, "iPhone Test");

        let pin_resp = client
            .post(format!("{}/api/items/{}/pin", base, created.id))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert!(pin_resp.status().is_success());

        let items: Vec<crate::models::FlowItem> = client
            .get(format!("{}/api/items", base))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(items.len(), 1);
        assert!(items[0].pinned);

        let file_item = mgr
            .state
            .save_uploaded_bytes("hello.txt", b"velo flow file payload", "Desktop".into())
            .unwrap();
        let dl_bytes = client
            .get(format!("{}/api/files/{}?token={}", base, file_item.id, token))
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        assert_eq!(&dl_bytes[..], b"velo flow file payload");

        let status = mgr.status();
        assert!(status.running);
        assert!(status.qr_svg.contains("<svg"));


        // 8. Verify live WebSocket snapshot + real-time item push
        {
            use futures_util::StreamExt;
            let ws_url = format!("ws://127.0.0.1:{}/ws?token={}", port, token);
            let (mut ws_stream, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
            let first = ws_stream.next().await.unwrap().unwrap().into_text().unwrap();
            assert!(first.contains("snapshot"));
            mgr.state
                .create_text_item("Realtime WS ping".into(), None, "Desktop".into(), false)
                .unwrap();
            let second = ws_stream.next().await.unwrap().unwrap().into_text().unwrap();
            assert!(second.contains("Realtime WS ping"));
        }

        // 9. Verify iOS PWA manifest, apple-touch-icon, and /api/share Share Sheet endpoint
        let manifest_resp = client.get(format!("{}/manifest.webmanifest", base)).send().await.unwrap();
        assert!(manifest_resp.status().is_success());
        let manifest_txt = manifest_resp.text().await.unwrap();
        assert!(manifest_txt.contains("Velo Flow"));

        let icon_resp = client.get(format!("{}/apple-touch-icon.png", base)).send().await.unwrap();
        assert!(icon_resp.status().is_success());
        assert!(icon_resp.bytes().await.unwrap().starts_with(b"\x89PNG"));

        let shared_link = mk_url("https", "example.com", "/from-ios-share-sheet");
        let share_resp = client
            .post(format!("{}/api/share?token={}", base, token))
            .body(shared_link)
            .send()
            .await
            .unwrap();
        assert!(share_resp.status().is_success());
        let share_json: serde_json::Value = share_resp.json().await.unwrap();
        assert_eq!(share_json["ok"], true);
        assert_eq!(share_json["item"]["kind"], "link");

        // 10. Verify Opera GX Cloud E2EE credentials & AES-256-GCM encrypt/decrypt roundtrip
        let creds = store.get_or_create_flow_cloud_creds().unwrap();
        assert!(creds.room.starts_with("vf_"));
        let creds2 = store.get_or_create_flow_cloud_creds().unwrap();
        assert_eq!(creds.room, creds2.room);
        assert_eq!(creds.key_b64url, creds2.key_b64url);
        let wire = crate::flow::e2ee_encrypt_bytes(&creds.key_b64url, b"hello opera gx cloud flow").unwrap();
        assert_ne!(&wire[..], b"hello opera gx cloud flow");
        let plain = crate::flow::e2ee_decrypt_bytes(&creds.key_b64url, &wire).unwrap();
        assert_eq!(&plain[..], b"hello opera gx cloud flow");

        mgr.stop().await;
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
            &mk_url("https", "github.com", "/tostiee32-rgb/Velo")
        ));
        assert!(crate::commands::is_dangerous_executable(std::path::Path::new("installer.exe")));
        assert!(crate::commands::is_dangerous_executable(std::path::Path::new("script.ps1")));
        assert!(!crate::commands::is_dangerous_executable(std::path::Path::new("photo.png")));
    }

    #[tokio::test]
    async fn flow_security_neutralizes_svg_xss_and_rate_limits_pairing() {
        let dir = TempDir::new().unwrap();
        let store = Arc::new(Storage::open_in_dir(dir.path().to_path_buf()).unwrap());
        let settings = BrowserSettings::default();
        let mgr = crate::flow::FlowManager::new(store.clone(), &settings);
        let port = mgr.start(0, "auto".into()).await.unwrap();
        let base = format!("{}://127.0.0.1:{}", "http", port);
        let client = reqwest::Client::new();

        let valid_code = mgr.state.current_pair_code();
        let pair_resp: serde_json::Value = client
            .post(format!("{}/api/pair", base))
            .json(&serde_json::json!({ "code": valid_code, "device_name": "SecTest" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let token = pair_resp["token"].as_str().unwrap().to_string();

        let svg_item = mgr
            .state
            .save_uploaded_bytes("evil.svg", b"<svg onload=alert(1)></svg>", "SecTest".into())
            .unwrap();
        let resp = client
            .get(format!("{}/api/files/{}?token={}", base, svg_item.id, token))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        assert_eq!(
            resp.headers().get("content-type").and_then(|v| v.to_str().ok()),
            Some("application/octet-stream")
        );
        assert!(resp
            .headers()
            .get("content-disposition")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .starts_with("attachment;"));
        assert_eq!(
            resp.headers().get("x-content-type-options").and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
        assert!(resp
            .headers()
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .contains("sandbox"));

        for _ in 0..5 {
            let r = client
                .post(format!("{}/api/pair", base))
                .json(&serde_json::json!({ "code": "000001" }))
                .send()
                .await
                .unwrap();
            assert_eq!(r.status(), reqwest::StatusCode::UNAUTHORIZED);
        }
        let blocked = client
            .post(format!("{}/api/pair", base))
            .json(&serde_json::json!({ "code": "000001" }))
            .send()
            .await
            .unwrap();
        assert_eq!(blocked.status(), reqwest::StatusCode::TOO_MANY_REQUESTS);

        mgr.stop().await;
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

        let sample_list = "! Title: EasyList\n||ads.tracker.test^\n0.0.0.0 banner.evil.org\nplain-ad.net\n";
        let parsed = crate::shield::parse_adblock_domain_list(sample_list, 50);
        assert!(parsed.contains(&"ads.tracker.test".to_string()));
        assert!(parsed.contains(&"banner.evil.org".to_string()));
        assert!(parsed.contains(&"plain-ad.net".to_string()));
    }

    #[test]
    fn site_filter_modes_and_adblock_script_modes_work() {
        let dir = TempDir::new().unwrap();
        let store = Storage::open_in_dir(dir.path().to_path_buf()).unwrap();

        assert_eq!(store.get_site_filter_mode("youtube.com"), 2);
        store.set_site_filter_mode("youtube.com", 0).unwrap();
        assert_eq!(store.get_site_filter_mode("youtube.com"), 0);
        assert!(store.get_shield_whitelist().unwrap().contains(&"youtube.com".to_string()));

        store.set_site_filter_mode("youtube.com", 3).unwrap();
        assert_eq!(store.get_site_filter_mode("youtube.com"), 3);
        assert!(!store.get_shield_whitelist().unwrap().contains(&"youtube.com".to_string()));

        // Independent per-extension site modes never mutate Velo Shield whitelist
        assert_eq!(store.get_ext_site_mode("ext-adblock-ddkjiahe", "example.com"), 2);
        store.set_ext_site_mode("ext-adblock-ddkjiahe", "example.com", 0).unwrap();
        assert_eq!(store.get_ext_site_mode("ext-adblock-ddkjiahe", "example.com"), 0);
        assert!(!store.get_shield_whitelist().unwrap().contains(&"example.com".to_string()));

        assert!(crate::shield::ShieldEngine::document_start_adblock_script(0, "ext", "tok123").is_empty());
        assert!(crate::shield::ShieldEngine::document_start_adblock_script(1, "ext", "tok123").is_empty());
        assert!(crate::shield::ShieldEngine::document_start_adblock_script(2, "ext", "tok123").contains("__VELO_SIG_tok123__BLOCKED__ext:"));
        assert!(crate::shield::ShieldEngine::document_start_adblock_script(3, "shield", "tok123").contains("ad-banner"));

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
        assert!(!crate::browser::is_allowed_web_navigation_url("velo://settings"));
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

        let dir = TempDir::new().unwrap();
        let store = Arc::new(Storage::open_in_dir(dir.path().to_path_buf()).unwrap());
        let settings = BrowserSettings::default();
        let mgr = crate::flow::FlowManager::new(store, &settings);
        let port = mgr.start(0, "auto".into()).await.unwrap();
        let base = format!("{}://127.0.0.1:{}", "http", port);
        let client = reqwest::Client::new();

        let csrf = client
            .post(format!("{}/api/pair", base))
            .header("Origin", mk_url("https", "evil.example", ""))
            .json(&serde_json::json!({ "code": "123456" }))
            .send()
            .await
            .unwrap();
        assert_eq!(csrf.status(), reqwest::StatusCode::FORBIDDEN);

        assert!(crate::flow::is_valid_flow_host_header("127.0.0.1:47832"));
        assert!(crate::flow::is_valid_flow_host_header("192.168.1.15:47832"));
        assert!(crate::flow::is_valid_flow_host_header("localhost:47832"));
        assert!(!crate::flow::is_valid_flow_host_header("evil.example:47832"));
        assert!(crate::flow::is_valid_flow_host_with_tunnel("abc123.lhr.life", Some("abc123.lhr.life")));
        assert!(!crate::flow::is_valid_flow_host_with_tunnel("evil.example", Some("abc123.lhr.life")));
        let sample_tunnel = mk_url("https", "abc123.lhr.life", "");
        assert_eq!(
            crate::flow::extract_tunnel_https_url(&format!("tunneled with tls termination, {}", sample_tunnel)),
            Some((sample_tunnel, "abc123.lhr.life".into()))
        );

        let first_code = mgr.state.current_pair_code();
        let ok_pair = client
            .post(format!("{}/api/pair", base))
            .json(&serde_json::json!({ "code": first_code, "device_name": "Phone" }))
            .send()
            .await
            .unwrap();
        assert_eq!(ok_pair.status(), reqwest::StatusCode::OK);
        let pair_json: serde_json::Value = ok_pair.json().await.unwrap();
        let valid_tok = pair_json["token"].as_str().unwrap().to_string();

        // Dynamic manifest embeds autologin ONLY for verified tokens (for iOS Home Screen persistence)
        let manifest_ok = client
            .get(format!("{}/manifest.webmanifest?token={}", base, valid_tok))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(manifest_ok.contains("autologin="));
        let manifest_bad = client
            .get(format!("{}/manifest.webmanifest?token=invalid_tok", base))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(!manifest_bad.contains("autologin="));

        // Rotating the pair code manually invalidates the previous code
        let second_code = mgr.state.regenerate_pair_code();
        assert_ne!(first_code, second_code);
        let replay = client
            .post(format!("{}/api/pair", base))
            .json(&serde_json::json!({ "code": first_code, "device_name": "Attacker" }))
            .send()
            .await
            .unwrap();
        assert_eq!(replay.status(), reqwest::StatusCode::UNAUTHORIZED);

        // 6. Strict Flow Origin port check blocks same-host cross-port attacks
        assert!(crate::flow::is_valid_flow_origin_header(
            &format!("{}://127.0.0.1:{}", "http", port),
            &format!("127.0.0.1:{}", port)
        ));
        assert!(!crate::flow::is_valid_flow_origin_header(
            &mk_url("http", "127.0.0.1:3000", ""),
            &format!("127.0.0.1:{}", port)
        ));
        let cross_port = client
            .post(format!("{}/api/pair", base))
            .header("Origin", mk_url("http", "127.0.0.1:3000", ""))
            .json(&serde_json::json!({ "code": second_code }))
            .send()
            .await
            .unwrap();
        assert_eq!(cross_port.status(), reqwest::StatusCode::FORBIDDEN);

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

        mgr.stop().await;
    }
}

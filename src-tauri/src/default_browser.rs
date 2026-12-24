use crate::models::DefaultBrowserStatus;

/// Extracts safe external `http://` / `https://` URLs from CLI arguments
/// (used when the OS launches Luma as the default browser to open a link).
pub fn extract_cli_urls(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in args.iter().skip(1) {
        let trimmed = raw.trim().trim_matches('"').trim();
        if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.len() > 4096 {
            continue;
        }
        if (trimmed.starts_with("https://") || trimmed.starts_with("http://"))
            && crate::browser::is_allowed_web_navigation_url(trimmed)
        {
            out.push(trimmed.to_string());
            if out.len() >= 8 {
                break;
            }
        }
    }
    out
}

#[cfg(target_os = "windows")]
mod platform_impl {
    use super::DefaultBrowserStatus;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
    use winreg::RegKey;

    const PROG_ID: &str = "LumaHTML";
    const APP_NAME: &str = "Luma";
    const APP_DESC: &str = "Luma — Ultra-lightweight browser with built-in Flow sync";
    const CAP_PATH: &str = r"Software\Clients\StartMenuInternet\Luma\Capabilities";

    #[link(name = "shell32")]
    extern "system" {
        fn SHChangeNotify(
            w_event_id: i32,
            u_flags: u32,
            dw_item1: *const core::ffi::c_void,
            dw_item2: *const core::ffi::c_void,
        );
    }

    fn current_exe_clean() -> Result<String, String> {
        let exe = std::env::current_exe()
            .and_then(std::fs::canonicalize)
            .map_err(|e| format!("Failed to locate Luma executable: {}", e))?;
        let s = exe
            .to_str()
            .ok_or_else(|| "Luma executable path is not valid UTF-8".to_string())?
            .trim_start_matches(r"\\?\")
            .to_string();
        if s.is_empty() || s.chars().any(|c| c.is_control()) {
            return Err("Invalid Luma executable path".into());
        }
        Ok(s)
    }

    fn friendly_handler_name(prog_id: &str) -> String {
        let lower = prog_id.to_ascii_lowercase();
        if lower == "lumahtml" {
            "Luma".into()
        } else if lower.starts_with("chromehtml") {
            "Google Chrome".into()
        } else if lower.starts_with("msedgehtm") {
            "Microsoft Edge".into()
        } else if lower.starts_with("bravehtml") {
            "Brave".into()
        } else if lower.starts_with("firefoxurl") || lower.starts_with("firefoxhtml") {
            "Firefox".into()
        } else if lower.starts_with("operagx") {
            "Opera GX".into()
        } else if lower.starts_with("opera") {
            "Opera".into()
        } else if lower.starts_with("vivaldi") {
            "Vivaldi".into()
        } else if prog_id.trim().is_empty() {
            "None".into()
        } else {
            prog_id.to_string()
        }
    }

    fn read_user_choice_prog_id(scheme: &str) -> String {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let path = format!(
            r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\{}\UserChoice",
            scheme
        );
        hkcu.open_subkey_with_flags(&path, KEY_READ)
            .ok()
            .and_then(|k| k.get_value::<String, _>("ProgId").ok())
            .unwrap_or_default()
    }

    pub fn ensure_registered() -> Result<(), String> {
        let exe = current_exe_clean()?;
        let icon = format!("{},0", exe);
        let open_cmd = format!("\"{}\" \"%1\"", exe);
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);

        // 1. ProgID handler (HKCU\Software\Classes\LumaHTML)
        let (cls, _) = hkcu
            .create_subkey(format!(r"Software\Classes\{}", PROG_ID))
            .map_err(|e| format!("Registry error (ProgId): {}", e))?;
        let _ = cls.set_value("", &"Luma HTML Document");
        let _ = cls.set_value("URL Protocol", &"");

        let (cls_icon, _) = cls
            .create_subkey("DefaultIcon")
            .map_err(|e| format!("Registry error (DefaultIcon): {}", e))?;
        let _ = cls_icon.set_value("", &icon);

        let (cls_app, _) = cls
            .create_subkey("Application")
            .map_err(|e| format!("Registry error (Application): {}", e))?;
        let _ = cls_app.set_value("ApplicationName", &APP_NAME);
        let _ = cls_app.set_value("ApplicationDescription", &APP_DESC);
        let _ = cls_app.set_value("ApplicationIcon", &icon);

        let (cls_cmd, _) = cls
            .create_subkey(r"shell\open\command")
            .map_err(|e| format!("Registry error (command): {}", e))?;
        let _ = cls_cmd.set_value("", &open_cmd);

        // 2. StartMenuInternet registration (HKCU\Software\Clients\StartMenuInternet\Luma)
        let (client, _) = hkcu
            .create_subkey(r"Software\Clients\StartMenuInternet\Luma")
            .map_err(|e| format!("Registry error (StartMenuInternet): {}", e))?;
        let _ = client.set_value("", &APP_NAME);

        let (c_icon, _) = client
            .create_subkey("DefaultIcon")
            .map_err(|e| format!("Registry error (client icon): {}", e))?;
        let _ = c_icon.set_value("", &icon);

        let (c_cmd, _) = client
            .create_subkey(r"shell\open\command")
            .map_err(|e| format!("Registry error (client cmd): {}", e))?;
        let _ = c_cmd.set_value("", &open_cmd);

        let (caps, _) = client
            .create_subkey("Capabilities")
            .map_err(|e| format!("Registry error (Capabilities): {}", e))?;
        let _ = caps.set_value("ApplicationName", &APP_NAME);
        let _ = caps.set_value("ApplicationDescription", &APP_DESC);
        let _ = caps.set_value("ApplicationIcon", &icon);

        let (sm, _) = caps
            .create_subkey("StartMenu")
            .map_err(|e| format!("Registry error (StartMenu): {}", e))?;
        let _ = sm.set_value("StartMenuInternet", &APP_NAME);

        let (urls, _) = caps
            .create_subkey("URLAssociations")
            .map_err(|e| format!("Registry error (URLAssociations): {}", e))?;
        let _ = urls.set_value("http", &PROG_ID);
        let _ = urls.set_value("https", &PROG_ID);

        let (files, _) = caps
            .create_subkey("FileAssociations")
            .map_err(|e| format!("Registry error (FileAssociations): {}", e))?;
        for ext in [".htm", ".html", ".shtml", ".xht", ".xhtml", ".webp", ".svg", ".pdf"] {
            let _ = files.set_value(ext, &PROG_ID);
        }

        // 3. Register under HKCU\Software\RegisteredApplications (no UAC/admin required)
        let (reg_apps, _) = hkcu
            .create_subkey(r"Software\RegisteredApplications")
            .map_err(|e| format!("Registry error (RegisteredApplications): {}", e))?;
        let _ = reg_apps.set_value(APP_NAME, &CAP_PATH);

        // Notify Windows Shell / Settings immediately so Luma appears in Default Apps
        unsafe {
            SHChangeNotify(0x0800_0000, 0x0000, core::ptr::null(), core::ptr::null());
        }
        Ok(())
    }

    pub fn get_status() -> DefaultBrowserStatus {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let registered = hkcu
            .open_subkey_with_flags(r"Software\RegisteredApplications", KEY_READ)
            .ok()
            .and_then(|k| k.get_value::<String, _>(APP_NAME).ok())
            .is_some();

        let https_prog = read_user_choice_prog_id("https");
        let http_prog = read_user_choice_prog_id("http");
        let is_default = https_prog.eq_ignore_ascii_case(PROG_ID)
            && (http_prog.is_empty() || http_prog.eq_ignore_ascii_case(PROG_ID));
        let current = if !https_prog.is_empty() {
            friendly_handler_name(&https_prog)
        } else {
            friendly_handler_name(&http_prog)
        };

        DefaultBrowserStatus {
            is_default,
            registered,
            current_handler: current,
            platform: "windows".into(),
            can_auto_open_settings: true,
        }
    }

    pub fn request_set_default() -> Result<(String, DefaultBrowserStatus), String> {
        ensure_registered()?;
        let deep_link = "ms-settings:defaultapps?registeredAppUser=Luma";
        if open::that(deep_link).is_err() {
            open::that("ms-settings:defaultapps")
                .map_err(|e| format!("Could not open Windows Default Apps settings: {}", e))?;
        }
        let status = get_status();
        Ok((
            "Opened Windows Default Apps for Luma — click 'Set default' at the top to finish."
                .into(),
            status,
        ))
    }
}

#[cfg(target_os = "linux")]
mod platform_impl {
    use super::DefaultBrowserStatus;

    pub fn ensure_registered() -> Result<(), String> {
        let Some(data_home) = dirs::data_local_dir() else {
            return Ok(());
        };
        let apps_dir = data_home.join("applications");
        let _ = std::fs::create_dir_all(&apps_dir);
        let desktop_path = apps_dir.join("luma.desktop");
        if let Ok(exe) = std::env::current_exe().and_then(std::fs::canonicalize) {
            if let Some(exe_str) = exe.to_str() {
                let content = format!(
                    "[Desktop Entry]\nType=Application\nName=Luma\nComment=Luma Browser\nExec=\"{}\" %u\nTerminal=false\nCategories=Network;WebBrowser;\nMimeType=x-scheme-handler/http;x-scheme-handler/https;text/html;application/xhtml+xml;\n",
                    exe_str.replace('"', "\\\"")
                );
                let _ = std::fs::write(desktop_path, content);
            }
        }
        Ok(())
    }

    pub fn get_status() -> DefaultBrowserStatus {
        let cur = std::process::Command::new("xdg-settings")
            .args(["get", "default-web-browser"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        let is_default = cur.to_ascii_lowercase().contains("luma");
        DefaultBrowserStatus {
            is_default,
            registered: true,
            current_handler: if cur.is_empty() { "System default".into() } else { cur },
            platform: "linux".into(),
            can_auto_open_settings: true,
        }
    }

    pub fn request_set_default() -> Result<(String, DefaultBrowserStatus), String> {
        ensure_registered()?;
        let _ = std::process::Command::new("xdg-settings")
            .args(["set", "default-web-browser", "luma.desktop"])
            .status();
        let _ = std::process::Command::new("xdg-mime")
            .args(["default", "luma.desktop", "x-scheme-handler/http", "x-scheme-handler/https"])
            .status();
        let status = get_status();
        let msg = if status.is_default {
            "Luma is now your default browser.".into()
        } else {
            "Registered Luma as a browser. Select Luma in your desktop environment's Default Applications settings.".into()
        };
        Ok((msg, status))
    }
}

#[cfg(target_os = "macos")]
mod platform_impl {
    use super::DefaultBrowserStatus;

    pub fn ensure_registered() -> Result<(), String> {
        Ok(())
    }

    pub fn get_status() -> DefaultBrowserStatus {
        DefaultBrowserStatus {
            is_default: false,
            registered: true,
            current_handler: "macOS System Settings".into(),
            platform: "macos".into(),
            can_auto_open_settings: true,
        }
    }

    pub fn request_set_default() -> Result<(String, DefaultBrowserStatus), String> {
        let _ = open::that("x-apple.systempreferences:com.apple.Desktop-Settings.extension");
        Ok((
            "Opened System Settings — choose Luma under 'Default web browser'.".into(),
            get_status(),
        ))
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
mod platform_impl {
    use super::DefaultBrowserStatus;

    pub fn ensure_registered() -> Result<(), String> {
        Ok(())
    }

    pub fn get_status() -> DefaultBrowserStatus {
        DefaultBrowserStatus {
            is_default: false,
            registered: false,
            current_handler: "Unknown".into(),
            platform: "other".into(),
            can_auto_open_settings: false,
        }
    }

    pub fn request_set_default() -> Result<(String, DefaultBrowserStatus), String> {
        Err("Setting default browser is not supported on this platform.".into())
    }
}

pub fn ensure_registered_current_user() -> Result<(), String> {
    platform_impl::ensure_registered()
}

pub fn get_status() -> DefaultBrowserStatus {
    platform_impl::get_status()
}

pub fn request_set_default() -> Result<(String, DefaultBrowserStatus), String> {
    platform_impl::request_set_default()
}

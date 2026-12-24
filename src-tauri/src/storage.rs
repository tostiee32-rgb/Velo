use crate::models::{
    Bookmark, BrowserSettings, ChromeImportSummary, DownloadItem, FlowItem, GoogleAccountEntry, GoogleAccountsState,
    HistoryEntry, SavedLogin, SavedSession, Userscript,
};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use uuid::Uuid;

pub struct Storage {
    conn: Mutex<Connection>,
    vault: crate::vault::VaultCipher,
    pub data_dir: PathBuf,
    pub flow_files_dir: PathBuf,
}

impl Storage {
    pub fn open_in_dir(data_dir: PathBuf) -> Result<Self, String> {
        std::fs::create_dir_all(&data_dir).map_err(|e| format!("create data dir: {}", e))?;
        let flow_files_dir = data_dir.join("flow_files");
        std::fs::create_dir_all(&flow_files_dir)
            .map_err(|e| format!("create flow_files dir: {}", e))?;

        let mut db_path = data_dir.join("luma.db");
        if !db_path.exists() && data_dir.join("velo.db").is_file() {
            db_path = data_dir.join("velo.db");
        }
        let conn = Connection::open(&db_path).map_err(|e| format!("open sqlite: {}", e))?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| e.to_string())?;
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(|e| e.to_string())?;
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|e| e.to_string())?;

        crate::vault::restrict_file_permissions(&db_path);
        let vault = crate::vault::VaultCipher::load_or_create(&data_dir)?;
        let storage = Self {
            conn: Mutex::new(conn),
            vault,
            data_dir,
            flow_files_dir,
        };
        storage.migrate()?;
        storage.seed_defaults()?;
        storage.migrate_plaintext_passwords()?;
        Ok(storage)
    }

    pub fn default_data_dir() -> PathBuf {
        let base = dirs::data_local_dir()
            .or_else(dirs::config_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        let current = base.join("LumaBrowser");
        let previous = base.join("VeloBrowser");
        if !current.join("luma.db").exists() && previous.join("velo.db").is_file() {
            return previous;
        }
        current
    }

    fn migrate(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS kv_store (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                url TEXT NOT NULL UNIQUE,
                title TEXT NOT NULL,
                visit_count INTEGER NOT NULL DEFAULT 1,
                last_visited INTEGER NOT NULL,
                favicon TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_history_last_visited ON history(last_visited DESC);

            CREATE TABLE IF NOT EXISTS bookmarks (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                url TEXT NOT NULL,
                folder TEXT NOT NULL DEFAULT 'Bookmarks Bar',
                position INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL,
                favicon TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_bookmarks_folder ON bookmarks(folder, position);

            CREATE TABLE IF NOT EXISTS downloads (
                id TEXT PRIMARY KEY,
                filename TEXT NOT NULL,
                url TEXT NOT NULL,
                path TEXT NOT NULL,
                status TEXT NOT NULL,
                size_bytes INTEGER NOT NULL DEFAULT 0,
                started_at INTEGER NOT NULL,
                finished_at INTEGER
            );
            CREATE INDEX IF NOT EXISTS idx_downloads_started ON downloads(started_at DESC);

            CREATE TABLE IF NOT EXISTS userscripts (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                description TEXT NOT NULL,
                match_pattern TEXT NOT NULL,
                code TEXT NOT NULL,
                css TEXT NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 0,
                built_in INTEGER NOT NULL DEFAULT 0,
                icon TEXT NOT NULL DEFAULT ''
            );

            CREATE TABLE IF NOT EXISTS flow_items (
                id TEXT PRIMARY KEY,
                kind TEXT NOT NULL,
                content TEXT NOT NULL,
                title TEXT,
                file_name TEXT,
                file_path TEXT,
                file_size INTEGER,
                mime_type TEXT,
                sender_name TEXT NOT NULL,
                pinned INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_flow_created ON flow_items(pinned DESC, created_at DESC);

            CREATE TABLE IF NOT EXISTS flow_devices (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                token TEXT NOT NULL UNIQUE,
                paired_at INTEGER NOT NULL,
                last_seen INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS domain_zoom (
                host TEXT PRIMARY KEY,
                zoom REAL NOT NULL
            );

            CREATE TABLE IF NOT EXISTS shield_whitelist (
                host TEXT PRIMARY KEY
            );

            CREATE TABLE IF NOT EXISTS site_filter_modes (
                host TEXT PRIMARY KEY,
                mode INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS ext_site_modes (
                ext_id TEXT NOT NULL,
                host TEXT NOT NULL,
                mode INTEGER NOT NULL,
                PRIMARY KEY (ext_id, host)
            );

            CREATE TABLE IF NOT EXISTS favicon_cache (
                host TEXT PRIMARY KEY,
                data_url TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS saved_logins (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                url TEXT NOT NULL,
                username TEXT NOT NULL,
                password TEXT NOT NULL,
                note TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_logins_url ON saved_logins(url);

            CREATE TABLE IF NOT EXISTS threat_domains (
                domain TEXT PRIMARY KEY,
                kind TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS shield_feed_domains (
                domain TEXT PRIMARY KEY
            );
            ",
        )
        .map_err(|e| format!("sqlite migrate: {}", e))?;
        let _ = conn.execute(
            "ALTER TABLE userscripts ADD COLUMN icon TEXT NOT NULL DEFAULT ''",
            [],
        );
        // Upgrade Dark Reader built-in icon if blank
        let _ = conn.execute(
            "UPDATE userscripts SET icon = 'assets/icons/darkreader.png' WHERE id = 'builtin-dark-reader' AND (icon IS NULL OR icon = '')",
            [],
        );
        // Upgrade any previously installed uBlock extensions to clean standalone names & real upstream icons
        let _ = conn.execute(
            "UPDATE userscripts SET name = 'uBlock Origin Lite', icon = 'assets/icons/ubol-on.png', description = 'Standalone MV3-style content blocker with per-site filtering modes and YouTube ad-slot removal.' WHERE id = 'ext-adblock-ddkjiahe'",
            [],
        );
        let _ = conn.execute(
            "UPDATE userscripts SET name = 'uBlock Origin', icon = 'assets/icons/ubo-on.png', description = 'Standalone ad & tracker blocker with per-site filtering modes and YouTube ad-slot removal.' WHERE id = 'ext-adblock-cjpalhdl'",
            [],
        );
        // One-time upgrade from legacy /s2/favicons to Chrome's high-res faviconV2 endpoint
        let fav_ver: Option<String> = conn
            .query_row(
                "SELECT value FROM kv_store WHERE key = 'favicon_cache_version'",
                [],
                |r| r.get(0),
            )
            .optional()
            .unwrap_or(None);
        if fav_ver.as_deref() != Some("v6_hidpi_streamed") {
            let _ = conn.execute("DELETE FROM favicon_cache", []);
            let _ = conn.execute(
                "INSERT OR REPLACE INTO kv_store (key, value) VALUES ('favicon_cache_version', 'v6_hidpi_streamed')",
                [],
            );
        }
        // One-time default switch: reset open tabs on close ("newtab") instead of restoring old tabs
        let st_mig: Option<String> = conn
            .query_row(
                "SELECT value FROM kv_store WHERE key = 'startup_default_newtab_v1'",
                [],
                |r| r.get(0),
            )
            .optional()
            .unwrap_or(None);
        if st_mig.as_deref() != Some("done") {
            if let Ok(Some(raw_cfg)) = conn
                .query_row(
                    "SELECT value FROM kv_store WHERE key = 'settings'",
                    [],
                    |r| r.get::<_, String>(0),
                )
                .optional()
            {
                if let Ok(mut val) = serde_json::from_str::<serde_json::Value>(&raw_cfg) {
                    if val.get("startupMode").and_then(|v| v.as_str()) == Some("restore") {
                        val["startupMode"] = serde_json::Value::String("newtab".into());
                        if let Ok(updated) = serde_json::to_string(&val) {
                            let _ = conn.execute(
                                "INSERT OR REPLACE INTO kv_store (key, value) VALUES ('settings', ?1)",
                                params![updated],
                            );
                        }
                    }
                }
            }
            let _ = conn.execute("DELETE FROM kv_store WHERE key = 'session_state'", []);
            let _ = conn.execute(
                "INSERT OR REPLACE INTO kv_store (key, value) VALUES ('startup_default_newtab_v1', 'done')",
                [],
            );
        }
        let _ = conn.execute(
            "UPDATE downloads SET status = 'canceled' WHERE status = 'downloading'",
            [],
        );
        Ok(())
    }

    fn seed_defaults(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let seeded: Option<String> = conn
            .query_row(
                "SELECT value FROM kv_store WHERE key = 'seeded_v1'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        if seeded.is_some() {
            return Ok(());
        }

        let now = Utc::now().timestamp();
        let _ = now;
        // Start with a clean Bookmarks Bar so users only see bookmarks they explicitly add or import.

        let builtin_scripts = [
            (
                "builtin-dark-reader",
                "Dark Reader Lite",
                "Smart CSS dark mode filter for bright websites (preserves images and videos).",
                "*",
                "",
                "html { filter: invert(0.92) hue-rotate(180deg) !important; background: #111 !important; } img, video, picture, canvas, iframe { filter: invert(1) hue-rotate(180deg) !important; }",
                0i64,
            ),
            (
                "builtin-video-speed",
                "Video Speed Hotkeys",
                "Press [ to slow down HTML5 videos (-0.25x), ] to speed up (+0.25x), and \\ to reset to 1.0x.",
                "*",
                "document.addEventListener('keydown', (e) => { if (['INPUT','TEXTAREA'].includes(document.activeElement?.tagName) || document.activeElement?.isContentEditable) return; const v = document.querySelector('video'); if (!v) return; if (e.key === ']') v.playbackRate = Math.min(4, +(v.playbackRate + 0.25).toFixed(2)); if (e.key === '[') v.playbackRate = Math.max(0.25, +(v.playbackRate - 0.25).toFixed(2)); if (e.key === '\\\\') v.playbackRate = 1.0; });",
                "",
                1i64,
            ),
            (
                "builtin-clean-urls",
                "Clean Tracking URLs",
                "Strips utm_*, fbclid, gclid, and ref tracking parameters from the address bar cleanly.",
                "*",
                "(function(){ try { const u = new URL(location.href); let changed = false; ['utm_source','utm_medium','utm_campaign','utm_term','utm_content','fbclid','gclid','mc_cid','mc_eid'].forEach(k => { if (u.searchParams.has(k)) { u.searchParams.delete(k); changed = true; } }); if (changed) history.replaceState(null, '', u.toString()); } catch(_){} })();",
                "",
                1i64,
            ),
            (
                "builtin-focus-scroll",
                "Minimal Scrollbars",
                "Applies sleek, thin dark scrollbars across all websites.",
                "*",
                "",
                "::-webkit-scrollbar { width: 8px; height: 8px; } ::-webkit-scrollbar-track { background: transparent; } ::-webkit-scrollbar-thumb { background: rgba(130,140,160,0.4); border-radius: 4px; } ::-webkit-scrollbar-thumb:hover { background: rgba(130,140,160,0.65); }",
                1i64,
            ),
        ];

        for (id, name, desc, pat, code, css, enabled) in builtin_scripts {
            conn.execute(
                "INSERT OR IGNORE INTO userscripts (id, name, description, match_pattern, code, css, enabled, built_in)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1)",
                params![id, name, desc, pat, code, css, enabled],
            )
            .map_err(|e| e.to_string())?;
        }

        conn.execute(
            "INSERT OR REPLACE INTO kv_store (key, value) VALUES ('seeded_v1', '1')",
            [],
        )
        .map_err(|e| e.to_string())?;

        Ok(())
    }

    pub fn load_settings(&self) -> BrowserSettings {
        let Ok(conn) = self.conn.lock() else {
            return BrowserSettings::default();
        };
        let raw: Option<String> = conn
            .query_row(
                "SELECT value FROM kv_store WHERE key = 'settings'",
                [],
                |row| row.get(0),
            )
            .optional()
            .ok()
            .flatten();

        let mut settings: BrowserSettings = match raw {
            Some(json) => serde_json::from_str(&json).unwrap_or_default(),
            None => BrowserSettings::default(),
        };
        crate::omnibox::upgrade_internal_url(&mut settings.homepage_url);
        for url in &mut settings.startup_urls {
            crate::omnibox::upgrade_internal_url(url);
        }
        for shortcut in &mut settings.ntp_shortcuts {
            if crate::omnibox::upgrade_internal_url(&mut shortcut.url)
                && shortcut.url == "luma://flow" && shortcut.title == "Velo Flow"
            {
                shortcut.title = "Luma Flow".into();
            }
        }
        if settings.flow_device_name == "Velo Desktop"
            || (settings.flow_device_name.starts_with("Velo (") && settings.flow_device_name.ends_with(')'))
        {
            settings.flow_device_name.replace_range(..4, "Luma");
        }
        // Upgrade legacy 19 MB Cloudflare ceiling to new chunked 100 MB default
        if settings.flow_max_upload_mb == 19 {
            settings.flow_max_upload_mb = 100;
        }
        settings
    }

    pub fn save_settings(&self, settings: &BrowserSettings) -> Result<(), String> {
        let json = serde_json::to_string(settings).map_err(|e| e.to_string())?;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT OR REPLACE INTO kv_store (key, value) VALUES ('settings', ?1)",
            params![json],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn load_session(&self) -> Option<SavedSession> {
        let conn = self.conn.lock().ok()?;
        let raw: String = conn
            .query_row(
                "SELECT value FROM kv_store WHERE key = 'session_state'",
                [],
                |row| row.get(0),
            )
            .optional()
            .ok()
            .flatten()?;
        let mut session: SavedSession = serde_json::from_str(&raw).ok()?;
        for tab in &mut session.tabs {
            if crate::omnibox::upgrade_internal_url(&mut tab.url) {
                tab.title = crate::omnibox::internal_page_title(&tab.url);
            }
        }
        Some(session)
    }

    pub fn save_session(&self, session: &SavedSession) -> Result<(), String> {
        let json = serde_json::to_string(session).map_err(|e| e.to_string())?;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT OR REPLACE INTO kv_store (key, value) VALUES ('session_state', ?1)",
            params![json],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn clear_session(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM kv_store WHERE key = 'session_state'", [])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_google_accounts(&self) -> GoogleAccountsState {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(_) => return GoogleAccountsState::default(),
        };
        conn.query_row(
            "SELECT value FROM kv_store WHERE key = 'google_accounts_v1'",
            [],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<GoogleAccountsState>(&raw).ok())
        .unwrap_or_default()
    }

    fn save_google_accounts(&self, st: &GoogleAccountsState) -> Result<(), String> {
        let json = serde_json::to_string(st).map_err(|e| e.to_string())?;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT OR REPLACE INTO kv_store (key, value) VALUES ('google_accounts_v1', ?1)",
            params![json],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn upsert_google_account(
        &self,
        email: &str,
        name: &str,
        avatar_data_url: Option<&str>,
    ) -> Result<GoogleAccountsState, String> {
        let mut st = self.get_google_accounts();
        let now = Utc::now().timestamp();
        let raw_email = email.trim().to_ascii_lowercase();
        let clean_name = name.trim().chars().take(80).collect::<String>();
        let clean_avatar = avatar_data_url
            .filter(|u| u.starts_with("data:image/"))
            .map(|u| u.to_string());

        if raw_email.is_empty() || !raw_email.contains('@') || raw_email.len() > 180 {
            if let Some(av) = clean_avatar {
                if let Some(active_em) = st.active_email.clone() {
                    if let Some(acc) = st
                        .accounts
                        .iter_mut()
                        .find(|a| a.email.eq_ignore_ascii_case(&active_em))
                    {
                        acc.avatar_data_url = av;
                        if !clean_name.is_empty() && (acc.name.is_empty() || acc.name == "Google Account") {
                            acc.name = clean_name;
                        }
                        acc.last_used = now;
                        self.save_google_accounts(&st)?;
                        return Ok(st);
                    }
                }
                let placeholder = "signed-in@google";
                if let Some(acc) = st.accounts.iter_mut().find(|a| a.email == placeholder) {
                    acc.avatar_data_url = av;
                    if !clean_name.is_empty() {
                        acc.name = clean_name;
                    }
                    acc.last_used = now;
                } else {
                    st.accounts.push(GoogleAccountEntry {
                        email: placeholder.into(),
                        name: if clean_name.is_empty() { "Google Account".into() } else { clean_name },
                        avatar_data_url: av,
                        last_used: now,
                    });
                }
                st.active_email = Some(placeholder.into());
                self.save_google_accounts(&st)?;
            }
            return Ok(st);
        }

        let placeholder_avatar = st
            .accounts
            .iter()
            .find(|a| a.email == "signed-in@google")
            .map(|a| a.avatar_data_url.clone())
            .filter(|u| u.starts_with("data:image/"));
        st.accounts.retain(|a| a.email != "signed-in@google");

        let email_clean = raw_email;
        let final_avatar = clean_avatar.or(placeholder_avatar);

        if let Some(existing) = st
            .accounts
            .iter_mut()
            .find(|a| a.email.eq_ignore_ascii_case(&email_clean))
        {
            if !clean_name.is_empty() {
                existing.name = clean_name;
            }
            if let Some(av) = final_avatar {
                existing.avatar_data_url = av;
            }
            existing.last_used = now;
        } else {
            st.accounts.push(GoogleAccountEntry {
                email: email_clean.clone(),
                name: if clean_name.is_empty() {
                    email_clean.clone()
                } else {
                    clean_name
                },
                avatar_data_url: final_avatar.unwrap_or_default(),
                last_used: now,
            });
        }
        st.accounts.sort_by(|a, b| b.last_used.cmp(&a.last_used));
        if st.accounts.len() > 10 {
            st.accounts.truncate(10);
        }
        st.active_email = Some(email_clean);
        self.save_google_accounts(&st)?;
        Ok(st)
    }

    pub fn set_active_google_account(&self, email: &str) -> Result<GoogleAccountsState, String> {
        let mut st = self.get_google_accounts();
        let now = Utc::now().timestamp();
        if let Some(acc) = st
            .accounts
            .iter_mut()
            .find(|a| a.email.eq_ignore_ascii_case(email.trim()))
        {
            acc.last_used = now;
            st.active_email = Some(acc.email.clone());
            st.accounts.sort_by(|a, b| b.last_used.cmp(&a.last_used));
            self.save_google_accounts(&st)?;
        }
        Ok(st)
    }

    pub fn clear_active_google_account(&self) -> Result<GoogleAccountsState, String> {
        let mut st = self.get_google_accounts();
        st.active_email = None;
        self.save_google_accounts(&st)?;
        Ok(st)
    }

    pub fn record_visit(&self, url: &str, title: &str, favicon: Option<&str>) -> Result<(), String> {
        if url.is_empty() || crate::omnibox::is_internal_url(url) || url == "about:blank" {
            return Ok(());
        }
        let now = Utc::now().timestamp();
        let display_title = if title.trim().is_empty() { url } else { title };
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO history (url, title, visit_count, last_visited, favicon)
             VALUES (?1, ?2, 1, ?3, ?4)
             ON CONFLICT(url) DO UPDATE SET
               title = CASE WHEN length(excluded.title) > 0 THEN excluded.title ELSE history.title END,
               visit_count = history.visit_count + 1,
               last_visited = excluded.last_visited,
               favicon = COALESCE(excluded.favicon, history.favicon)",
            params![url, display_title, now, favicon],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn update_history_title(&self, url: &str, title: &str) -> Result<(), String> {
        if url.is_empty() || title.trim().is_empty() || crate::omnibox::is_internal_url(url) {
            return Ok(());
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE history SET title = ?1 WHERE url = ?2",
            params![title, url],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_history(&self, query: &str, limit: usize) -> Result<Vec<HistoryEntry>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let q = query.trim();
        let mut entries = Vec::new();
        if q.is_empty() {
            let mut stmt = conn
                .prepare(
                    "SELECT id, url, title, visit_count, last_visited, favicon
                     FROM history ORDER BY last_visited DESC LIMIT ?1",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![limit as i64], |r| {
                    Ok(HistoryEntry {
                        id: r.get(0)?,
                        url: r.get(1)?,
                        title: r.get(2)?,
                        visit_count: r.get(3)?,
                        last_visited: r.get(4)?,
                        favicon: r.get(5)?,
                    })
                })
                .map_err(|e| e.to_string())?;
            for row in rows.flatten() {
                entries.push(row);
            }
        } else {
            let like = format!("%{}%", q);
            let mut stmt = conn
                .prepare(
                    "SELECT id, url, title, visit_count, last_visited, favicon
                     FROM history
                     WHERE title LIKE ?1 OR url LIKE ?1
                     ORDER BY last_visited DESC LIMIT ?2",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![like, limit as i64], |r| {
                    Ok(HistoryEntry {
                        id: r.get(0)?,
                        url: r.get(1)?,
                        title: r.get(2)?,
                        visit_count: r.get(3)?,
                        last_visited: r.get(4)?,
                        favicon: r.get(5)?,
                    })
                })
                .map_err(|e| e.to_string())?;
            for row in rows.flatten() {
                entries.push(row);
            }
        }
        Ok(entries)
    }

    pub fn delete_history_entry(&self, id: i64) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM history WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn clear_history(&self, range: &str) -> Result<usize, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let now = Utc::now().timestamp();
        let cutoff = match range {
            "hour" => Some(now - 3600),
            "day" => Some(now - 86_400),
            "week" => Some(now - 7 * 86_400),
            "month" => Some(now - 30 * 86_400),
            _ => None,
        };
        let count = match cutoff {
            Some(ts) => conn
                .execute("DELETE FROM history WHERE last_visited >= ?1", params![ts])
                .map_err(|e| e.to_string())?,
            None => conn
                .execute("DELETE FROM history", [])
                .map_err(|e| e.to_string())?,
        };
        Ok(count)
    }

    pub fn get_bookmarks(&self) -> Result<Vec<Bookmark>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, title, url, folder, position, created_at, favicon
                 FROM bookmarks ORDER BY folder ASC, position ASC, created_at ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                let mut url: String = r.get(2)?;
                crate::omnibox::upgrade_internal_url(&mut url);
                Ok(Bookmark {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    url,
                    folder: r.get(3)?,
                    position: r.get(4)?,
                    created_at: r.get(5)?,
                    favicon: r.get(6)?,
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    pub fn add_bookmark(
        &self,
        title: &str,
        url: &str,
        folder: &str,
    ) -> Result<Bookmark, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let folder_clean = if folder.trim().is_empty() {
            "Bookmarks Bar"
        } else {
            folder.trim()
        };
        let next_pos: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM bookmarks WHERE folder = ?1",
                params![folder_clean],
                |r| r.get(0),
            )
            .unwrap_or(0);

        let bm = Bookmark {
            id: Uuid::new_v4().to_string(),
            title: if title.trim().is_empty() {
                url.to_string()
            } else {
                title.trim().to_string()
            },
            url: url.trim().to_string(),
            folder: folder_clean.to_string(),
            position: next_pos,
            created_at: Utc::now().timestamp(),
            favicon: crate::omnibox::favicon_url_for(url),
        };
        conn.execute(
            "INSERT INTO bookmarks (id, title, url, folder, position, created_at, favicon)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                bm.id,
                bm.title,
                bm.url,
                bm.folder,
                bm.position,
                bm.created_at,
                bm.favicon
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(bm)
    }

    pub fn update_bookmark(
        &self,
        id: &str,
        title: &str,
        url: &str,
        folder: &str,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let fav = crate::omnibox::favicon_url_for(url);
        conn.execute(
            "UPDATE bookmarks SET title = ?1, url = ?2, folder = ?3, favicon = ?4 WHERE id = ?5",
            params![title.trim(), url.trim(), folder.trim(), fav, id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_bookmark(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM bookmarks WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_bookmark_by_url(&self, url: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let trimmed = url.trim().trim_end_matches('/');
        let with_slash = format!("{}/", trimmed);
        let legacy = trimmed.strip_prefix("luma://").map(|path| format!("velo://{path}"));
        conn.execute(
            "DELETE FROM bookmarks WHERE url IN (?1, ?2, ?3, ?4, ?4 || '/')",
            params![url, trimmed, with_slash, legacy],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn clear_bookmarks_folder(&self, folder: &str) -> Result<usize, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let n = conn
            .execute("DELETE FROM bookmarks WHERE folder = ?1", params![folder])
            .map_err(|e| e.to_string())?;
        Ok(n)
    }

    pub fn import_bookmarks_html(&self, html: &str) -> Result<usize, String> {
        let parsed = crate::omnibox::parse_bookmarks_html(html);
        let existing = self.get_bookmarks()?;
        let existing_urls: std::collections::HashSet<String> =
            existing.into_iter().map(|b| b.url).collect();
        let mut added = 0;
        for (title, url, folder) in parsed {
            if !existing_urls.contains(&url) {
                self.add_bookmark(&title, &url, &folder)?;
                added += 1;
            }
        }
        Ok(added)
    }

    pub fn upsert_download(&self, item: &DownloadItem) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT OR REPLACE INTO downloads
             (id, filename, url, path, status, size_bytes, started_at, finished_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                item.id,
                item.filename,
                item.url,
                item.path,
                item.status,
                item.size_bytes as i64,
                item.started_at,
                item.finished_at
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_downloads(&self) -> Result<Vec<DownloadItem>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, filename, url, path, status, size_bytes, started_at, finished_at
                 FROM downloads ORDER BY started_at DESC LIMIT 200",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(DownloadItem {
                    id: r.get(0)?,
                    filename: r.get(1)?,
                    url: r.get(2)?,
                    path: r.get(3)?,
                    status: r.get(4)?,
                    size_bytes: r.get::<_, i64>(5)?.max(0) as u64,
                    started_at: r.get(6)?,
                    finished_at: r.get(7)?,
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    pub fn delete_download(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM downloads WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn clear_downloads(&self) -> Result<(), String> {
        self.clear_downloads_except(&[])
    }

    pub fn clear_downloads_except(&self, active_ids: &[String]) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        if active_ids.is_empty() {
            conn.execute("DELETE FROM downloads WHERE status != 'downloading'", [])
                .map_err(|e| e.to_string())?;
        } else {
            let placeholders = vec!["?"; active_ids.len()].join(", ");
            let sql = format!(
                "DELETE FROM downloads WHERE status != 'downloading' AND id NOT IN ({})",
                placeholders
            );
            let params_refs: Vec<&dyn rusqlite::ToSql> = active_ids
                .iter()
                .map(|id| id as &dyn rusqlite::ToSql)
                .collect();
            conn.execute(&sql, params_refs.as_slice())
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn get_userscripts(&self) -> Result<Vec<Userscript>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, name, description, match_pattern, code, css, enabled, built_in, COALESCE(icon, '')
                 FROM userscripts ORDER BY built_in DESC, name ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(Userscript {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    description: r.get(2)?,
                    match_pattern: r.get(3)?,
                    code: r.get(4)?,
                    css: r.get(5)?,
                    enabled: r.get::<_, i64>(6)? != 0,
                    built_in: r.get::<_, i64>(7)? != 0,
                    icon: r.get::<_, String>(8).unwrap_or_default(),
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    pub fn save_userscript(&self, script: &Userscript) -> Result<Userscript, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut s = script.clone();
        if s.id.trim().is_empty() {
            s.id = Uuid::new_v4().to_string();
        }
        conn.execute(
            "INSERT OR REPLACE INTO userscripts
             (id, name, description, match_pattern, code, css, enabled, built_in, icon)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                s.id,
                s.name,
                s.description,
                s.match_pattern,
                s.code,
                s.css,
                if s.enabled { 1 } else { 0 },
                if s.built_in { 1 } else { 0 },
                s.icon
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(s)
    }

    pub fn toggle_userscript(&self, id: &str, enabled: bool) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE userscripts SET enabled = ?1 WHERE id = ?2",
            params![if enabled { 1 } else { 0 }, id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_userscript(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM userscripts WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_domain_zoom(&self, host: &str) -> Option<f64> {
        let conn = self.conn.lock().ok()?;
        conn.query_row(
            "SELECT zoom FROM domain_zoom WHERE host = ?1",
            params![host],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn set_domain_zoom(&self, host: &str, zoom: f64) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT OR REPLACE INTO domain_zoom (host, zoom) VALUES (?1, ?2)",
            params![host, zoom],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_shield_whitelist(&self) -> Result<Vec<String>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT host FROM shield_whitelist ORDER BY host ASC")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    pub fn set_shield_whitelist(&self, host: &str, whitelisted: bool) -> Result<(), String> {
        let norm = crate::shield::normalize_domain(host);
        if norm.is_empty() {
            return Ok(());
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        if whitelisted {
            conn.execute(
                "INSERT OR IGNORE INTO shield_whitelist (host) VALUES (?1)",
                params![norm],
            )
            .map_err(|e| e.to_string())?;
            let _ = conn.execute(
                "INSERT OR REPLACE INTO site_filter_modes (host, mode) VALUES (?1, 0)",
                params![norm],
            );
        } else {
            conn.execute("DELETE FROM shield_whitelist WHERE host = ?1", params![norm])
                .map_err(|e| e.to_string())?;
            let _ = conn.execute(
                "INSERT OR REPLACE INTO site_filter_modes (host, mode) VALUES (?1, 2)",
                params![norm],
            );
        }
        Ok(())
    }

    pub fn get_site_filter_mode(&self, host: &str) -> u8 {
        let norm = crate::shield::normalize_domain(host);
        if norm.is_empty() {
            return 2;
        }
        let Ok(conn) = self.conn.lock() else {
            return 2;
        };
        let is_wl: Option<String> = conn
            .query_row(
                "SELECT host FROM shield_whitelist WHERE host = ?1",
                params![norm],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten();
        if is_wl.is_some() {
            return 0;
        }
        let mode: Option<i64> = conn
            .query_row(
                "SELECT mode FROM site_filter_modes WHERE host = ?1",
                params![norm],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten();
        mode.map(|m| m.clamp(0, 3) as u8).unwrap_or(2)
    }

    pub fn set_site_filter_mode(&self, host: &str, mode: u8) -> Result<(), String> {
        let norm = crate::shield::normalize_domain(host);
        if norm.is_empty() {
            return Ok(());
        }
        let m = mode.min(3);
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT OR REPLACE INTO site_filter_modes (host, mode) VALUES (?1, ?2)",
            params![norm, m as i64],
        )
        .map_err(|e| e.to_string())?;
        if m == 0 {
            conn.execute(
                "INSERT OR IGNORE INTO shield_whitelist (host) VALUES (?1)",
                params![norm],
            )
            .map_err(|e| e.to_string())?;
        } else {
            conn.execute("DELETE FROM shield_whitelist WHERE host = ?1", params![norm])
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn get_ext_site_mode(&self, ext_id: &str, host: &str) -> u8 {
        let norm = crate::shield::normalize_domain(host);
        if norm.is_empty() || ext_id.trim().is_empty() {
            return 2;
        }
        let Ok(conn) = self.conn.lock() else {
            return 2;
        };
        let mode: Option<i64> = conn
            .query_row(
                "SELECT mode FROM ext_site_modes WHERE ext_id = ?1 AND host = ?2",
                params![ext_id, norm],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten();
        mode.map(|m| m.clamp(0, 3) as u8).unwrap_or(2)
    }

    pub fn set_ext_site_mode(&self, ext_id: &str, host: &str, mode: u8) -> Result<(), String> {
        let norm = crate::shield::normalize_domain(host);
        if norm.is_empty() || ext_id.trim().is_empty() {
            return Ok(());
        }
        let m = mode.min(3);
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT OR REPLACE INTO ext_site_modes (ext_id, host, mode) VALUES (?1, ?2, ?3)",
            params![ext_id, norm, m as i64],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_cached_favicons(
        &self,
        hosts: &[String],
    ) -> Result<HashMap<String, (String, i64)>, String> {
        let mut out = HashMap::new();
        if hosts.is_empty() {
            return Ok(out);
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT data_url, updated_at FROM favicon_cache WHERE host = ?1")
            .map_err(|e| e.to_string())?;
        for raw in hosts {
            let norm = crate::shield::normalize_domain(raw);
            if norm.is_empty() || out.contains_key(&norm) {
                continue;
            }
            if let Ok(Some((data_url, updated_at))) = stmt
                .query_row(params![&norm], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
                })
                .optional()
            {
                if data_url.starts_with("data:image/") {
                    out.insert(norm, (data_url, updated_at));
                }
            }
        }
        Ok(out)
    }

    pub fn save_cached_favicon(&self, host: &str, data_url: &str) -> Result<(), String> {
        let norm = crate::shield::normalize_domain(host);
        if norm.is_empty() || !data_url.starts_with("data:image/") {
            return Ok(());
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT OR REPLACE INTO favicon_cache (host, data_url, updated_at) VALUES (?1, ?2, ?3)",
            params![norm, data_url, Utc::now().timestamp()],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn add_flow_item(&self, item: &FlowItem) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO flow_items
             (id, kind, content, title, file_name, file_path, file_size, mime_type, sender_name, pinned, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                item.id,
                item.kind,
                item.content,
                item.title,
                item.file_name,
                item.file_path,
                item.file_size.map(|v| v as i64),
                item.mime_type,
                item.sender_name,
                if item.pinned { 1 } else { 0 },
                item.created_at
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_flow_items(&self, limit: usize) -> Result<Vec<FlowItem>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, kind, content, title, file_name, file_path, file_size, mime_type, sender_name, pinned, created_at
                 FROM flow_items
                 ORDER BY pinned DESC, created_at DESC
                 LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                Ok(FlowItem {
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    content: r.get(2)?,
                    title: r.get(3)?,
                    file_name: r.get(4)?,
                    file_path: r.get(5)?,
                    file_size: r.get::<_, Option<i64>>(6)?.map(|v| v.max(0) as u64),
                    mime_type: r.get(7)?,
                    sender_name: r.get(8)?,
                    pinned: r.get::<_, i64>(9)? != 0,
                    created_at: r.get(10)?,
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    pub fn get_flow_item_by_id(&self, id: &str) -> Result<Option<FlowItem>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT id, kind, content, title, file_name, file_path, file_size, mime_type, sender_name, pinned, created_at
             FROM flow_items WHERE id = ?1",
            params![id],
            |r| {
                Ok(FlowItem {
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    content: r.get(2)?,
                    title: r.get(3)?,
                    file_name: r.get(4)?,
                    file_path: r.get(5)?,
                    file_size: r.get::<_, Option<i64>>(6)?.map(|v| v.max(0) as u64),
                    mime_type: r.get(7)?,
                    sender_name: r.get(8)?,
                    pinned: r.get::<_, i64>(9)? != 0,
                    created_at: r.get(10)?,
                })
            },
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    pub fn update_flow_item_file_path(
        &self,
        id: &str,
        file_path: &str,
        file_size: u64,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE flow_items SET file_path = ?1, file_size = ?2 WHERE id = ?3",
            params![file_path, file_size as i64, id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn toggle_pin_flow_item(&self, id: &str) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let current: Option<i64> = conn
            .query_row(
                "SELECT pinned FROM flow_items WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let new_val = if current.unwrap_or(0) == 0 { 1 } else { 0 };
        conn.execute(
            "UPDATE flow_items SET pinned = ?1 WHERE id = ?2",
            params![new_val, id],
        )
        .map_err(|e| e.to_string())?;
        Ok(new_val != 0)
    }

    pub fn delete_flow_item(&self, id: &str) -> Result<(), String> {
        let item = self.get_flow_item_by_id(id)?;
        if let Some(it) = item {
            if let Some(path) = it.file_path {
                let p = Path::new(&path);
                if p.starts_with(&self.flow_files_dir) {
                    let _ = std::fs::remove_file(p);
                }
            }
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM flow_items WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn clear_flow_items(&self) -> Result<(), String> {
        let paths: Vec<String> = {
            let conn = self.conn.lock().map_err(|e| e.to_string())?;
            let mut stmt = conn
                .prepare("SELECT file_path FROM flow_items WHERE file_path IS NOT NULL")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            rows.flatten().collect()
        };
        if let Ok(base_dir) = std::fs::canonicalize(&self.flow_files_dir) {
            for path in paths {
                if let Ok(canon) = std::fs::canonicalize(&path) {
                    if canon.starts_with(&base_dir) {
                        let _ = std::fs::remove_file(canon);
                    }
                }
            }
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM flow_items", [])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_logins(&self, query: &str) -> Result<Vec<SavedLogin>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let q = query.trim();
        if q.is_empty() {
            let mut stmt = conn
                .prepare(
                    "SELECT id, name, url, username, password, note, created_at, updated_at
                     FROM saved_logins ORDER BY updated_at DESC, name ASC LIMIT 1000",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| {
                    Ok(SavedLogin {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        url: r.get(2)?,
                        username: r.get(3)?,
                        password: self.vault.decrypt(&r.get::<_, String>(4)?),
                        note: r.get(5)?,
                        created_at: r.get(6)?,
                        updated_at: r.get(7)?,
                    })
                })
                .map_err(|e| e.to_string())?;
            Ok(rows.flatten().collect())
        } else {
            let like = format!("%{}%", q);
            let mut stmt = conn
                .prepare(
                    "SELECT id, name, url, username, password, note, created_at, updated_at
                     FROM saved_logins
                     WHERE name LIKE ?1 OR url LIKE ?1 OR username LIKE ?1 OR note LIKE ?1
                     ORDER BY updated_at DESC, name ASC LIMIT 500",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![like], |r| {
                    Ok(SavedLogin {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        url: r.get(2)?,
                        username: r.get(3)?,
                        password: self.vault.decrypt(&r.get::<_, String>(4)?),
                        note: r.get(5)?,
                        created_at: r.get(6)?,
                        updated_at: r.get(7)?,
                    })
                })
                .map_err(|e| e.to_string())?;
            Ok(rows.flatten().collect())
        }
    }

    pub fn save_login(&self, login: &SavedLogin) -> Result<SavedLogin, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let now = Utc::now().timestamp();
        let mut item = login.clone();
        if item.id.trim().is_empty() {
            item.id = Uuid::new_v4().to_string();
        }
        if item.created_at == 0 {
            item.created_at = now;
        }
        item.updated_at = now;
        if item.name.trim().is_empty() {
            item.name = crate::shield::extract_host(&item.url).unwrap_or_else(|| item.url.clone());
        }
        let enc_pass = self.vault.encrypt(&item.password)?;
        conn.execute(
            "INSERT OR REPLACE INTO saved_logins
             (id, name, url, username, password, note, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                item.id,
                item.name,
                item.url,
                item.username,
                enc_pass,
                item.note,
                item.created_at,
                item.updated_at
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(item)
    }

    pub fn delete_login(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM saved_logins WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn import_logins_csv(&self, csv_text: &str) -> Result<usize, String> {
        let rows = parse_csv_rows(csv_text);
        if rows.is_empty() {
            return Ok(0);
        }
        let header: Vec<String> = rows[0]
            .iter()
            .map(|h| h.trim().trim_start_matches('\u{feff}').to_ascii_lowercase())
            .collect();

        let idx_of = |names: &[&str]| -> Option<usize> {
            header.iter().position(|h| names.iter().any(|n| h == n))
        };
        let i_name = idx_of(&["name", "title", "site"]);
        let i_url = idx_of(&["url", "origin", "website", "login_uri"]);
        let i_user = idx_of(&["username", "user", "email", "login_username"]);
        let i_pass = idx_of(&["password", "pass", "login_password"]);
        let i_note = idx_of(&["note", "notes", "extra"]);

        let has_header = i_url.is_some() || i_user.is_some() || i_pass.is_some();
        let start = if has_header { 1 } else { 0 };
        let (ci_name, ci_url, ci_user, ci_pass, ci_note) = if has_header {
            (i_name, i_url, i_user, i_pass, i_note)
        } else {
            (Some(0), Some(1), Some(2), Some(3), Some(4))
        };

        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let now = Utc::now().timestamp();
        let mut count = 0usize;

        for row in rows.iter().skip(start) {
            let get_col = |ci: Option<usize>| -> String {
                ci.and_then(|idx| row.get(idx))
                    .map(|s| s.trim().to_string())
                    .unwrap_or_default()
            };
            let url = get_col(ci_url);
            let username = get_col(ci_user);
            let password = get_col(ci_pass);
            let note = get_col(ci_note);
            let mut name = get_col(ci_name);

            if url.is_empty() && username.is_empty() && password.is_empty() {
                continue;
            }
            if name.is_empty() {
                name = crate::shield::extract_host(&url).unwrap_or_else(|| url.clone());
            }

            let existing_id: Option<String> = conn
                .query_row(
                    "SELECT id FROM saved_logins WHERE url = ?1 AND username = ?2 LIMIT 1",
                    params![url, username],
                    |r| r.get(0),
                )
                .optional()
                .ok()
                .flatten();

            let enc_pw = self.vault.encrypt(&password).unwrap_or_default();
            if let Some(eid) = existing_id {
                let _ = conn.execute(
                    "UPDATE saved_logins SET name = ?1, password = ?2, note = ?3, updated_at = ?4 WHERE id = ?5",
                    params![name, enc_pw, note, now, eid],
                );
            } else {
                let _ = conn.execute(
                    "INSERT INTO saved_logins (id, name, url, username, password, note, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![Uuid::new_v4().to_string(), name, url, username, enc_pw, note, now, now],
                );
            }
            count += 1;
        }
        Ok(count)
    }

    pub fn export_logins_csv(&self) -> Result<String, String> {
        let logins = self.get_logins("")?;
        let mut out = String::from("name,url,username,password,note\n");
        for l in logins {
            out.push_str(&format!(
                "{},{},{},{},{}\n",
                csv_escape_safe_text(&l.name),
                csv_escape(&l.url),
                csv_escape(&l.username),
                csv_escape(&l.password),
                csv_escape_safe_text(&l.note)
            ));
        }
        Ok(out)
    }

    pub fn import_chrome_bookmarks_json(&self, json_text: &str) -> Result<usize, String> {
        let root: serde_json::Value = serde_json::from_str(json_text)
            .map_err(|e| format!("Invalid Chrome Bookmarks JSON: {}", e))?;
        let mut collected: Vec<(String, String, String)> = Vec::new();

        fn walk_node(node: &serde_json::Value, folder: &str, out: &mut Vec<(String, String, String)>) {
            let kind = node.get("type").and_then(|v| v.as_str()).unwrap_or("");
            if kind == "url" {
                let name = node.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
                let url = node.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
                if url.starts_with("http://") || url.starts_with("https://") {
                    out.push((
                        if name.is_empty() { url.to_string() } else { name.to_string() },
                        url.to_string(),
                        folder.to_string(),
                    ));
                }
            } else if let Some(children) = node.get("children").and_then(|v| v.as_array()) {
                let next_folder = node
                    .get("name")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(folder);
                for child in children {
                    walk_node(child, next_folder, out);
                }
            }
        }

        if let Some(roots) = root.get("roots").and_then(|r| r.as_object()) {
            for (k, node) in roots {
                let default_folder = if k == "bookmark_bar" {
                    "Bookmarks Bar"
                } else {
                    "Other Bookmarks"
                };
                if let Some(children) = node.get("children").and_then(|v| v.as_array()) {
                    for child in children {
                        walk_node(child, default_folder, &mut collected);
                    }
                }
            }
        }

        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let now = Utc::now().timestamp();
        let mut count = 0usize;
        for (i, (title, url, folder)) in collected.into_iter().enumerate() {
            let exists: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM bookmarks WHERE url = ?1",
                    params![url],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if exists > 0 {
                continue;
            }
            let fav = crate::omnibox::favicon_url_for(&url);
            if conn
                .execute(
                    "INSERT INTO bookmarks (id, title, url, folder, position, created_at, favicon)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![Uuid::new_v4().to_string(), title, url, folder, i as i64, now, fav],
                )
                .is_ok()
            {
                count += 1;
            }
        }
        Ok(count)
    }

    pub fn import_chrome_local_data(
        &self,
        import_bookmarks: bool,
        import_history: bool,
    ) -> Result<ChromeImportSummary, String> {
        let profile_dirs = discover_chrome_profile_dirs();
        if profile_dirs.is_empty() {
            return Ok(ChromeImportSummary {
                bookmarks_imported: 0,
                history_imported: 0,
                profiles_scanned: 0,
                message: "No local Chrome profile folders found. You can still upload Chrome Bookmarks HTML/JSON or Password CSV manually.".into(),
            });
        }

        let mut total_bm = 0usize;
        let mut total_hist = 0usize;

        for pdir in &profile_dirs {
            if import_bookmarks {
                let bm_path = pdir.join("Bookmarks");
                if bm_path.is_file() {
                    if let Ok(raw) = std::fs::read_to_string(&bm_path) {
                        if let Ok(n) = self.import_chrome_bookmarks_json(&raw) {
                            total_bm += n;
                        }
                    }
                }
            }

            if import_history {
                let hist_src = pdir.join("History");
                if hist_src.is_file() {
                    let tmp_copy = std::env::temp_dir().join(format!(
                        "luma_chrome_hist_{}.sqlite",
                        Uuid::new_v4().simple()
                    ));
                    if std::fs::copy(&hist_src, &tmp_copy).is_ok() {
                        if let Ok(hconn) = Connection::open_with_flags(
                            &tmp_copy,
                            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
                        ) {
                            if let Ok(mut stmt) = hconn.prepare(
                                "SELECT url, title, visit_count, last_visit_time
                                 FROM urls
                                 WHERE url LIKE 'http://%' OR url LIKE 'https://%'
                                 ORDER BY last_visit_time DESC LIMIT 1500",
                            ) {
                                let rows: Vec<(String, String, i64, i64)> = stmt
                                    .query_map([], |r| {
                                        Ok((
                                            r.get::<_, String>(0)?,
                                            r.get::<_, String>(1).unwrap_or_default(),
                                            r.get::<_, i64>(2).unwrap_or(1),
                                            r.get::<_, i64>(3).unwrap_or(0),
                                        ))
                                    })
                                    .ok()
                                    .map(|iter| iter.flatten().collect())
                                    .unwrap_or_default();

                                if let Ok(conn) = self.conn.lock() {
                                    for (url, title, visits, chrome_us) in rows {
                                        let unix_ts = if chrome_us > 11_644_473_600_000_000 {
                                            (chrome_us / 1_000_000) - 11_644_473_600
                                        } else {
                                            Utc::now().timestamp()
                                        };
                                        let fav = crate::omnibox::favicon_url_for(&url);
                                        let clean_title = if title.trim().is_empty() {
                                            crate::shield::extract_host(&url)
                                                .unwrap_or_else(|| url.clone())
                                        } else {
                                            title
                                        };
                                        let exists: i64 = conn
                                            .query_row(
                                                "SELECT COUNT(*) FROM history WHERE url = ?1",
                                                params![url],
                                                |r| r.get(0),
                                            )
                                            .unwrap_or(0);
                                        if exists == 0
                                            && conn
                                                .execute(
                                                    "INSERT INTO history (url, title, visit_count, last_visited, favicon)
                                                     VALUES (?1, ?2, ?3, ?4, ?5)",
                                                    params![url, clean_title, visits.max(1), unix_ts, fav],
                                                )
                                                .is_ok()
                                        {
                                            total_hist += 1;
                                        }
                                    }
                                }
                            }
                        }
                        let _ = std::fs::remove_file(&tmp_copy);
                    }
                }
            }
        }

        Ok(ChromeImportSummary {
            bookmarks_imported: total_bm,
            history_imported: total_hist,
            profiles_scanned: profile_dirs.len(),
            message: format!(
                "Imported {} new bookmark(s) and {} history item(s) across {} Chrome profile(s).",
                total_bm,
                total_hist,
                profile_dirs.len()
            ),
        })
    }

    pub fn get_login_by_id(&self, id: &str) -> Result<Option<SavedLogin>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let item = conn
            .query_row(
                "SELECT id, name, url, username, password, note, created_at, updated_at
                 FROM saved_logins WHERE id = ?1",
                params![id],
                |r| {
                    Ok(SavedLogin {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        url: r.get(2)?,
                        username: r.get(3)?,
                        password: self.vault.decrypt(&r.get::<_, String>(4)?),
                        note: r.get(5)?,
                        created_at: r.get(6)?,
                        updated_at: r.get(7)?,
                    })
                },
            )
            .optional()
            .map_err(|e| e.to_string())?;
        Ok(item)
    }

    pub fn raw_password_column(&self, id: &str) -> Option<String> {
        let conn = self.conn.lock().ok()?;
        conn.query_row(
            "SELECT password FROM saved_logins WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
    }

    fn migrate_plaintext_passwords(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT id, password FROM saved_logins")
            .map_err(|e| e.to_string())?;
        let rows: Vec<(String, String)> = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?
            .flatten()
            .collect();
        drop(stmt);
        for (id, pw) in rows {
            if !pw.is_empty() && !crate::vault::VaultCipher::is_encrypted(&pw) {
                if let Ok(enc) = self.vault.encrypt(&pw) {
                    let _ = conn.execute(
                        "UPDATE saved_logins SET password = ?1 WHERE id = ?2",
                        params![enc, id],
                    );
                }
            }
        }
        Ok(())
    }

    pub fn load_threat_domains(&self) -> (Vec<(String, String)>, i64) {
        let Ok(conn) = self.conn.lock() else {
            return (vec![], 0);
        };
        let ts: i64 = conn
            .query_row(
                "SELECT value FROM kv_store WHERE key = 'threat_feed_updated'",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(0);
        let Ok(mut stmt) = conn.prepare("SELECT domain, kind FROM threat_domains") else {
            return (vec![], ts);
        };
        let list = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .ok()
            .map(|iter| iter.flatten().collect())
            .unwrap_or_default();
        (list, ts)
    }

    pub fn replace_threat_domains(&self, entries: &[(String, String)]) -> Result<i64, String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM threat_domains", [])
            .map_err(|e| e.to_string())?;
        {
            let mut stmt = tx
                .prepare("INSERT OR REPLACE INTO threat_domains (domain, kind) VALUES (?1, ?2)")
                .map_err(|e| e.to_string())?;
            for (domain, kind) in entries {
                let _ = stmt.execute(params![domain, kind]);
            }
        }
        let now = Utc::now().timestamp();
        tx.execute(
            "INSERT OR REPLACE INTO kv_store (key, value) VALUES ('threat_feed_updated', ?1)",
            params![now.to_string()],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(now)
    }

    pub fn load_shield_feed_domains(&self) -> (Vec<String>, i64) {
        let Ok(conn) = self.conn.lock() else {
            return (vec![], 0);
        };
        let ts: i64 = conn
            .query_row(
                "SELECT value FROM kv_store WHERE key = 'shield_feed_updated'",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(0);
        let Ok(mut stmt) = conn.prepare("SELECT domain FROM shield_feed_domains") else {
            return (vec![], ts);
        };
        let list = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .ok()
            .map(|iter| iter.flatten().collect())
            .unwrap_or_default();
        (list, ts)
    }

    pub fn replace_shield_feed_domains(&self, domains: &[String]) -> Result<i64, String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM shield_feed_domains", [])
            .map_err(|e| e.to_string())?;
        {
            let mut stmt = tx
                .prepare("INSERT OR IGNORE INTO shield_feed_domains (domain) VALUES (?1)")
                .map_err(|e| e.to_string())?;
            for dom in domains {
                let _ = stmt.execute(params![dom]);
            }
        }
        let now = Utc::now().timestamp();
        tx.execute(
            "INSERT OR REPLACE INTO kv_store (key, value) VALUES ('shield_feed_updated', ?1)",
            params![now.to_string()],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(now)
    }
}



fn discover_chrome_profile_dirs() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(local) = dirs::data_local_dir() {
        roots.push(local.join("Google").join("Chrome").join("User Data"));
        roots.push(local.join("Chromium").join("User Data"));
    }
    if let Some(cfg) = dirs::config_dir() {
        roots.push(cfg.join("google-chrome"));
        roots.push(cfg.join("chromium"));
        roots.push(cfg.join("Google").join("Chrome"));
    }
    let mut profiles = Vec::new();
    for root in roots {
        if !root.is_dir() {
            continue;
        }
        let default_p = root.join("Default");
        if default_p.is_dir() && !profiles.contains(&default_p) {
            profiles.push(default_p);
        }
        if let Ok(entries) = std::fs::read_dir(&root) {
            for ent in entries.flatten() {
                let p = ent.path();
                if p.is_dir() {
                    if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                        if name.starts_with("Profile ") && !profiles.contains(&p) {
                            profiles.push(p);
                        }
                    }
                }
            }
        }
    }
    profiles
}

fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn csv_escape_safe_text(s: &str) -> String {
    let trimmed_start = s.trim_start_matches([' ', '\t']);
    let dangerous = trimmed_start
        .chars()
        .next()
        .map(|c| matches!(c, '=' | '+' | '-' | '@' | '\t' | '\r'))
        .unwrap_or(false);
    if dangerous {
        csv_escape(&format!("'{}", s))
    } else {
        csv_escape(s)
    }
}

fn parse_csv_rows(input: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut cur_row = Vec::new();
    let mut cur_field = String::new();
    let mut in_quotes = false;
    let mut chars = input.chars().peekable();

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur_field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur_field.push(c);
            }
        } else {
            match c {
                '"' if cur_field.is_empty() => in_quotes = true,
                ',' => cur_row.push(std::mem::take(&mut cur_field)),
                '\n' => {
                    cur_row.push(std::mem::take(&mut cur_field));
                    if !(cur_row.len() == 1 && cur_row[0].trim().is_empty()) {
                        rows.push(std::mem::take(&mut cur_row));
                    } else {
                        cur_row.clear();
                    }
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    cur_row.push(std::mem::take(&mut cur_field));
                    if !(cur_row.len() == 1 && cur_row[0].trim().is_empty()) {
                        rows.push(std::mem::take(&mut cur_row));
                    } else {
                        cur_row.clear();
                    }
                }
                _ => cur_field.push(c),
            }
        }
    }
    if !cur_field.is_empty() || !cur_row.is_empty() {
        cur_row.push(cur_field);
        if !(cur_row.len() == 1 && cur_row[0].trim().is_empty()) {
            rows.push(cur_row);
        }
    }
    rows
}


#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SavedWindowBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
    #[serde(default)]
    pub monitor_name: Option<String>,
}

impl Storage {
    pub fn load_window_bounds(&self) -> Option<SavedWindowBounds> {
        let conn = self.conn.lock().ok()?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT value FROM kv_store WHERE key = 'main_window_bounds'",
                [],
                |r| r.get(0),
            )
            .optional()
            .unwrap_or(None);
        raw.and_then(|txt| serde_json::from_str::<SavedWindowBounds>(&txt).ok())
            .filter(|b| b.width >= 400 && b.height >= 300)
    }

    pub fn save_window_bounds(&self, bounds: &SavedWindowBounds) -> Result<(), String> {
        if bounds.width < 400 || bounds.height < 300 {
            return Ok(());
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let raw = serde_json::to_string(bounds).map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT OR REPLACE INTO kv_store (key, value) VALUES ('main_window_bounds', ?1)",
            params![raw],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }
}


#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FlowCloudCreds {
    pub room: String,
    pub key_b64url: String,
    pub auth_token: String,
}

impl Storage {
    pub fn get_or_create_flow_cloud_creds(&self) -> Result<FlowCloudCreds, String> {
        {
            let conn = self.conn.lock().map_err(|e| e.to_string())?;
            let existing: Option<String> = conn
                .query_row(
                    "SELECT value FROM kv_store WHERE key = 'flow_cloud_creds_v1'",
                    [],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            if let Some(raw) = existing {
                if let Ok(creds) = serde_json::from_str::<FlowCloudCreds>(&raw) {
                    if !creds.room.is_empty() && !creds.key_b64url.is_empty() && !creds.auth_token.is_empty() {
                        return Ok(creds);
                    }
                }
            }
        }
        self.regenerate_flow_cloud_creds()
    }

    pub fn regenerate_flow_cloud_creds(&self) -> Result<FlowCloudCreds, String> {
        use base64::Engine as _;
        use rand::RngCore;
        let mut key_bytes = [0u8; 32];
        let mut auth_bytes = [0u8; 24];
        rand::rngs::OsRng.fill_bytes(&mut key_bytes);
        rand::rngs::OsRng.fill_bytes(&mut auth_bytes);
        let creds = FlowCloudCreds {
            room: format!("vf_{}", Uuid::new_v4().simple()),
            key_b64url: base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(key_bytes),
            auth_token: base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(auth_bytes),
        };
        let raw = serde_json::to_string(&creds).map_err(|e| e.to_string())?;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT OR REPLACE INTO kv_store (key, value) VALUES ('flow_cloud_creds_v1', ?1)",
            params![raw],
        )
        .map_err(|e| e.to_string())?;
        Ok(creds)
    }

    pub fn upsert_flow_item_from_cloud(&self, item: &FlowItem) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let exists: bool = conn
            .query_row(
                "SELECT 1 FROM flow_items WHERE id = ?1",
                params![item.id],
                |_| Ok(true),
            )
            .optional()
            .map_err(|e| e.to_string())?
            .unwrap_or(false);
        if exists {
            conn.execute(
                "UPDATE flow_items SET pinned = ?1 WHERE id = ?2",
                params![if item.pinned { 1 } else { 0 }, item.id],
            )
            .map_err(|e| e.to_string())?;
            return Ok(false);
        }
        conn.execute(
            "INSERT INTO flow_items
             (id, kind, content, title, file_name, file_path, file_size, mime_type, sender_name, pinned, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                item.id,
                item.kind,
                item.content,
                item.title,
                item.file_name,
                item.file_path,
                item.file_size.map(|v| v as i64),
                item.mime_type,
                item.sender_name,
                if item.pinned { 1 } else { 0 },
                item.created_at
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(true)
    }
}

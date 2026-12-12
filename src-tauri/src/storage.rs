use crate::models::{
    Bookmark, BrowserSettings, DownloadItem, FlowDevice, FlowItem, HistoryEntry, SavedSession,
    Userscript,
};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use uuid::Uuid;

pub struct Storage {
    conn: Mutex<Connection>,
    pub data_dir: PathBuf,
    pub flow_files_dir: PathBuf,
}

impl Storage {
    pub fn open_in_dir(data_dir: PathBuf) -> Result<Self, String> {
        std::fs::create_dir_all(&data_dir).map_err(|e| format!("create data dir: {}", e))?;
        let flow_files_dir = data_dir.join("flow_files");
        std::fs::create_dir_all(&flow_files_dir)
            .map_err(|e| format!("create flow_files dir: {}", e))?;

        let db_path = data_dir.join("velo.db");
        let conn = Connection::open(&db_path).map_err(|e| format!("open sqlite: {}", e))?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| e.to_string())?;
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(|e| e.to_string())?;
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|e| e.to_string())?;

        let storage = Self {
            conn: Mutex::new(conn),
            data_dir,
            flow_files_dir,
        };
        storage.migrate()?;
        storage.seed_defaults()?;
        Ok(storage)
    }

    pub fn default_data_dir() -> PathBuf {
        dirs::data_local_dir()
            .or_else(dirs::config_dir)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("VeloBrowser")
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
                built_in INTEGER NOT NULL DEFAULT 0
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
            ",
        )
        .map_err(|e| format!("sqlite migrate: {}", e))?;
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
        let starter_bookmarks = [
            ("Google", format!("https://{}", "www.google.com"), "Bookmarks Bar"),
            ("GitHub", format!("https://{}", "github.com"), "Bookmarks Bar"),
            ("YouTube", format!("https://{}", "www.youtube.com"), "Bookmarks Bar"),
            ("Wikipedia", format!("https://{}", "en.wikipedia.org"), "Bookmarks Bar"),
            ("Velo Flow", "velo://flow".into(), "Bookmarks Bar"),
        ];

        for (i, (title, url, folder)) in starter_bookmarks.iter().enumerate() {
            let fav = crate::omnibox::favicon_url_for(url);
            conn.execute(
                "INSERT OR IGNORE INTO bookmarks (id, title, url, folder, position, created_at, favicon)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![Uuid::new_v4().to_string(), title, url, folder, i as i64, now, fav],
            )
            .map_err(|e| e.to_string())?;
        }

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

        match raw {
            Some(json) => serde_json::from_str(&json).unwrap_or_default(),
            None => BrowserSettings::default(),
        }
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
        serde_json::from_str(&raw).ok()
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
                Ok(Bookmark {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    url: r.get(2)?,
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
        conn.execute("DELETE FROM bookmarks WHERE url = ?1", params![url])
            .map_err(|e| e.to_string())?;
        Ok(())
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

    pub fn clear_downloads(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM downloads", [])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_userscripts(&self) -> Result<Vec<Userscript>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, name, description, match_pattern, code, css, enabled, built_in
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
             (id, name, description, match_pattern, code, css, enabled, built_in)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                s.id,
                s.name,
                s.description,
                s.match_pattern,
                s.code,
                s.css,
                if s.enabled { 1 } else { 0 },
                if s.built_in { 1 } else { 0 }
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
        } else {
            conn.execute("DELETE FROM shield_whitelist WHERE host = ?1", params![norm])
                .map_err(|e| e.to_string())?;
        }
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
        let items = self.get_flow_items(1000)?;
        for it in items {
            if let Some(path) = it.file_path {
                let p = Path::new(&path);
                if p.starts_with(&self.flow_files_dir) {
                    let _ = std::fs::remove_file(p);
                }
            }
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM flow_items", [])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn register_flow_device(&self, name: &str) -> Result<FlowDevice, String> {
        let now = Utc::now().timestamp();
        let dev = FlowDevice {
            id: Uuid::new_v4().to_string(),
            name: if name.trim().is_empty() {
                "Mobile Device".into()
            } else {
                name.trim().chars().take(60).collect()
            },
            token: format!("vflow_{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple()),
            paired_at: now,
            last_seen: now,
        };
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO flow_devices (id, name, token, paired_at, last_seen)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![dev.id, dev.name, dev.token, dev.paired_at, dev.last_seen],
        )
        .map_err(|e| e.to_string())?;
        Ok(dev)
    }

    pub fn verify_flow_token(&self, token: &str) -> Option<FlowDevice> {
        let conn = self.conn.lock().ok()?;
        let dev: FlowDevice = conn
            .query_row(
                "SELECT id, name, token, paired_at, last_seen FROM flow_devices WHERE token = ?1",
                params![token],
                |r| {
                    Ok(FlowDevice {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        token: r.get(2)?,
                        paired_at: r.get(3)?,
                        last_seen: r.get(4)?,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()?;
        let now = Utc::now().timestamp();
        let _ = conn.execute(
            "UPDATE flow_devices SET last_seen = ?1 WHERE id = ?2",
            params![now, dev.id],
        );
        Some(dev)
    }

    pub fn list_flow_devices(&self) -> Result<Vec<FlowDevice>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, name, token, paired_at, last_seen
                 FROM flow_devices ORDER BY last_seen DESC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(FlowDevice {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    token: r.get(2)?,
                    paired_at: r.get(3)?,
                    last_seen: r.get(4)?,
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    pub fn revoke_flow_device(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM flow_devices WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

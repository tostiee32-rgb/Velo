use crate::models::{BrowserSettings, FlowItem, FlowStatus};
use crate::storage::Storage;
use chrono::Utc;
use qrcode::render::svg;
use qrcode::QrCode;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

pub const FLOW_MAX_UPLOAD_MB: u64 = 100;
const CLOUD_UPLOAD_CHUNK_BYTES: usize = 1024 * 1024; // 1 MB chunks for DO SQLite

pub struct PendingFlowUpload {
    pub id: String,
    pub safe_name: String,
    pub dest_path: PathBuf,
    pub sender_name: String,
    pub written_bytes: u64,
    pub max_bytes: u64,
    pub header: Vec<u8>,
}
use std::time::Duration;
use tokio::sync::{broadcast, oneshot, Mutex};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "camelCase")]
pub enum FlowWsMessage {
    Snapshot { items: Vec<FlowItem> },
    ItemAdded { item: FlowItem },
    ItemDeleted { id: String },
    ItemPinned { id: String, pinned: bool },
    Cleared,
    DevicePaired { device_name: String },
}

pub type FlowEventCallback = Arc<dyn Fn(FlowWsMessage, Option<String>) + Send + Sync>;

pub struct FlowServerState {
    pub storage: Arc<Storage>,
    pub tx: broadcast::Sender<FlowWsMessage>,
    pub max_upload_mb: RwLock<u64>,
    pub auto_open_links: AtomicBool,
    pub on_event: RwLock<Option<FlowEventCallback>>,
    pub pending_uploads: std::sync::Mutex<HashMap<String, PendingFlowUpload>>,
}

impl FlowServerState {
    pub fn new(storage: Arc<Storage>, settings: &BrowserSettings) -> Arc<Self> {
        let (tx, _) = broadcast::channel(128);
        Arc::new(Self {
            storage,
            tx,
            max_upload_mb: RwLock::new(settings.flow_max_upload_mb.clamp(1, FLOW_MAX_UPLOAD_MB)),
            auto_open_links: AtomicBool::new(settings.flow_auto_open_links),
            on_event: RwLock::new(None),
            pending_uploads: std::sync::Mutex::new(HashMap::new()),
        })
    }

    pub fn set_event_callback(&self, cb: FlowEventCallback) {
        if let Ok(mut guard) = self.on_event.write() {
            *guard = Some(cb);
        }
    }

    pub fn update_settings(&self, settings: &BrowserSettings) {
        if let Ok(mut guard) = self.max_upload_mb.write() {
            *guard = settings.flow_max_upload_mb.clamp(1, FLOW_MAX_UPLOAD_MB);
        }
        self.auto_open_links
            .store(settings.flow_auto_open_links, Ordering::Relaxed);
    }

    pub fn broadcast_and_notify(&self, msg: FlowWsMessage, auto_open_url: Option<String>) {
        let _ = self.tx.send(msg.clone());
        if let Ok(guard) = self.on_event.read() {
            if let Some(cb) = guard.as_ref() {
                cb(msg, auto_open_url);
            }
        }
    }

    pub fn create_text_item(
        &self,
        content: String,
        title: Option<String>,
        sender_name: String,
        from_remote: bool,
    ) -> Result<FlowItem, String> {
        let trimmed = content.trim().to_string();
        if trimmed.is_empty() {
            return Err("Content cannot be empty".into());
        }
        if trimmed.len() > 65_536 {
            return Err("Text item exceeds 64 KB limit".into());
        }
        let is_link = trimmed.starts_with("http://") || trimmed.starts_with("https://");
        let kind = if is_link { "link" } else { "note" }.to_string();
        let item = FlowItem {
            id: Uuid::new_v4().to_string(),
            kind,
            content: trimmed.clone(),
            title: title.filter(|t| !t.trim().is_empty()),
            file_name: None,
            file_path: None,
            file_size: None,
            mime_type: None,
            sender_name,
            pinned: false,
            created_at: Utc::now().timestamp(),
        };
        if let Err(e) = self.storage.add_flow_item(&item) {
            return Err(e);
        }
        let auto_open = if from_remote && is_link && self.auto_open_links.load(Ordering::Relaxed) {
            Some(trimmed)
        } else {
            None
        };
        self.broadcast_and_notify(FlowWsMessage::ItemAdded { item: item.clone() }, auto_open);
        Ok(item)
    }

    pub fn max_upload_bytes(&self) -> u64 {
        self.max_upload_mb
            .read()
            .map(|v| (*v).clamp(1, FLOW_MAX_UPLOAD_MB) * 1024 * 1024)
            .unwrap_or(FLOW_MAX_UPLOAD_MB * 1024 * 1024)
    }

    pub fn begin_file_upload(
        &self,
        orig_filename: &str,
        total_size: u64,
        sender_name: String,
    ) -> Result<String, String> {
        let max_bytes = self.max_upload_bytes();
        if total_size > max_bytes {
            return Err(format!(
                "File exceeds Flow upload limit of {} MB",
                max_bytes / (1024 * 1024)
            ));
        }
        let safe_name = sanitize_filename(orig_filename);
        let id = Uuid::new_v4().to_string();
        let stored_name = format!("{}_{}", &id[..8], safe_name);
        let dest_path = self.storage.flow_files_dir.join(&stored_name);
        std::fs::File::create(&dest_path).map_err(|e| format!("create flow file: {}", e))?;
        let upload_id = Uuid::new_v4().to_string();
        let entry = PendingFlowUpload {
            id,
            safe_name,
            dest_path,
            sender_name,
            written_bytes: 0,
            max_bytes,
            header: Vec::with_capacity(32),
        };
        self.pending_uploads
            .lock()
            .map_err(|e| e.to_string())?
            .insert(upload_id.clone(), entry);
        Ok(upload_id)
    }

    pub fn append_file_upload_chunk(
        &self,
        upload_id: &str,
        chunk: &[u8],
    ) -> Result<u64, String> {
        let mut guard = self.pending_uploads.lock().map_err(|e| e.to_string())?;
        let entry = guard
            .get_mut(upload_id)
            .ok_or_else(|| "Upload session not found".to_string())?;
        let next_total = entry.written_bytes.saturating_add(chunk.len() as u64);
        if next_total > entry.max_bytes {
            let max_mb = entry.max_bytes / (1024 * 1024);
            let path = entry.dest_path.clone();
            guard.remove(upload_id);
            let _ = std::fs::remove_file(&path);
            return Err(format!("File exceeds Flow upload limit of {} MB", max_mb));
        }
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&entry.dest_path)
            .map_err(|e| format!("open flow file for append: {}", e))?;
        file.write_all(chunk)
            .map_err(|e| format!("append flow file chunk: {}", e))?;
        if entry.header.len() < 32 {
            let need = 32 - entry.header.len();
            let take = need.min(chunk.len());
            entry.header.extend_from_slice(&chunk[..take]);
        }
        entry.written_bytes = next_total;
        Ok(entry.written_bytes)
    }

    pub fn finish_file_upload(&self, upload_id: &str) -> Result<FlowItem, String> {
        let entry = self
            .pending_uploads
            .lock()
            .map_err(|e| e.to_string())?
            .remove(upload_id)
            .ok_or_else(|| "Upload session not found".to_string())?;

        crate::safebrowsing::apply_mark_of_the_web(&entry.dest_path, "luma-flow://cloud-relay");
        let (mime, kind) = detect_mime_and_kind(&entry.safe_name, &entry.header);

        let item = FlowItem {
            id: entry.id,
            kind,
            content: entry.safe_name.clone(),
            title: Some(entry.safe_name.clone()),
            file_name: Some(entry.safe_name),
            file_path: Some(entry.dest_path.to_string_lossy().to_string()),
            file_size: Some(entry.written_bytes),
            mime_type: Some(mime),
            sender_name: entry.sender_name,
            pinned: false,
            created_at: Utc::now().timestamp(),
        };
        if let Err(e) = self.storage.add_flow_item(&item) {
            let _ = std::fs::remove_file(&entry.dest_path);
            return Err(e);
        }
        self.broadcast_and_notify(FlowWsMessage::ItemAdded { item: item.clone() }, None);
        Ok(item)
    }

    pub fn cancel_file_upload(&self, upload_id: &str) {
        if let Ok(mut guard) = self.pending_uploads.lock() {
            if let Some(entry) = guard.remove(upload_id) {
                let _ = std::fs::remove_file(&entry.dest_path);
            }
        }
    }

    pub fn save_uploaded_bytes(
        &self,
        orig_filename: &str,
        bytes: &[u8],
        sender_name: String,
    ) -> Result<FlowItem, String> {
        let max_bytes = self.max_upload_bytes();
        if bytes.len() as u64 > max_bytes {
            return Err(format!(
                "File exceeds Flow upload limit of {} MB",
                max_bytes / (1024 * 1024)
            ));
        }

        let safe_name = sanitize_filename(orig_filename);
        let id = Uuid::new_v4().to_string();
        let stored_name = format!("{}_{}", &id[..8], safe_name);
        let dest_path: PathBuf = self.storage.flow_files_dir.join(&stored_name);
        std::fs::write(&dest_path, bytes).map_err(|e| format!("write flow file: {}", e))?;
        crate::safebrowsing::apply_mark_of_the_web(&dest_path, "luma-flow://cloud-relay");

        let (mime, kind) = detect_mime_and_kind(&safe_name, bytes);

        let item = FlowItem {
            id: id.clone(),
            kind,
            content: safe_name.clone(),
            title: Some(safe_name.clone()),
            file_name: Some(safe_name),
            file_path: Some(dest_path.to_string_lossy().to_string()),
            file_size: Some(bytes.len() as u64),
            mime_type: Some(mime),
            sender_name,
            pinned: false,
            created_at: Utc::now().timestamp(),
        };
        if let Err(e) = self.storage.add_flow_item(&item) {
            if let Some(fp) = &item.file_path {
                let _ = std::fs::remove_file(fp);
            }
            return Err(e);
        }
        self.broadcast_and_notify(FlowWsMessage::ItemAdded { item: item.clone() }, None);
        Ok(item)
    }
}

pub struct FlowManager {
    pub state: Arc<FlowServerState>,
    http_client: reqwest::Client,
    cloud_relay_url: RwLock<String>,
    cloud_connected: Arc<AtomicBool>,
    cloud_last_error: Arc<RwLock<Option<String>>>,
    cloud_shutdown_tx: Mutex<Option<oneshot::Sender<()>>>,
}

impl FlowManager {
    pub fn new(storage: Arc<Storage>, settings: &BrowserSettings) -> Self {
        let http_client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .pool_idle_timeout(Duration::from_secs(60))
            .tcp_keepalive(Duration::from_secs(30))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        Self {
            state: FlowServerState::new(storage, settings),
            http_client,
            cloud_relay_url: RwLock::new(normalize_cloud_relay_url(&settings.flow_remote_relay_url)),
            cloud_connected: Arc::new(AtomicBool::new(false)),
            cloud_last_error: Arc::new(RwLock::new(None)),
            cloud_shutdown_tx: Mutex::new(None),
        }
    }

    pub fn status(&self) -> FlowStatus {
        let cloud_relay_url = self
            .cloud_relay_url
            .read()
            .map(|g| g.clone())
            .unwrap_or_default();
        let cloud_active = !cloud_relay_url.is_empty();
        let cloud_connected = cloud_active && self.cloud_connected.load(Ordering::Relaxed);
        let cloud_error = if cloud_active {
            self.cloud_last_error.read().ok().and_then(|g| g.clone())
        } else {
            None
        };
        let pair_url = if cloud_active {
            if let Ok(creds) = self.state.storage.get_or_create_flow_cloud_creds() {
                format!(
                    "{}/#cloud=1&room={}&key={}&auth={}",
                    cloud_relay_url.trim_end_matches('/'),
                    creds.room,
                    creds.key_b64url,
                    creds.auth_token
                )
            } else {
                cloud_relay_url.clone()
            }
        } else {
            String::new()
        };
        let qr_svg = if pair_url.is_empty() {
            String::new()
        } else {
            render_qr_svg(&pair_url)
        };

        FlowStatus {
            pair_url,
            qr_svg,
            cloud_relay_url,
            cloud_active,
            cloud_connected,
            cloud_error,
        }
    }

    pub async fn stop_cloud_relay(&self) {
        {
            let mut guard = self.cloud_shutdown_tx.lock().await;
            if let Some(tx) = guard.take() {
                let _ = tx.send(());
            }
        }
        self.cloud_connected.store(false, Ordering::Relaxed);
    }

    pub async fn reset_pairing_key(&self) -> Result<(), String> {
        self.state.storage.regenerate_flow_cloud_creds()?;
        let current = self
            .cloud_relay_url
            .read()
            .map(|g| g.clone())
            .unwrap_or_default();
        if !current.is_empty() {
            self.configure_cloud_relay(current).await?;
        }
        Ok(())
    }

    pub async fn configure_cloud_relay(&self, raw_url: String) -> Result<String, String> {
        let clean = if raw_url.trim().is_empty() {
            String::new()
        } else {
            let norm = normalize_cloud_relay_url(&raw_url);
            if norm.is_empty() {
                return Err("Please enter a valid HTTPS Cloudflare Worker URL".into());
            }
            norm
        };

        self.stop_cloud_relay().await;
        if let Ok(mut e) = self.cloud_last_error.write() {
            *e = None;
        }
        if let Ok(mut u) = self.cloud_relay_url.write() {
            *u = clean.clone();
        }

        if clean.is_empty() {
            return Ok(String::new());
        }

        let creds = self.state.storage.get_or_create_flow_cloud_creds()?;
        let (tx, mut rx) = oneshot::channel::<()>();
        {
            let mut guard = self.cloud_shutdown_tx.lock().await;
            *guard = Some(tx);
        }

        let state_c = self.state.clone();
        let connected_c = self.cloud_connected.clone();
        let err_c = self.cloud_last_error.clone();
        let relay_url = clean.clone();
        let client = self.http_client.clone();

        tokio::spawn(async move {
            use base64::Engine as _;

            let mut last_seq: i64 = 0;
            let mut iv = tokio::time::interval(Duration::from_millis(1200));
            iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

            loop {
                tokio::select! {
                    _ = &mut rx => break,
                    _ = iv.tick() => {
                        let poll_url = format!("{}/r/{}/items?since={}", relay_url, creds.room, last_seq);
                        match client
                            .get(&poll_url)
                            .header("X-Flow-Auth", &creds.auth_token)
                            .timeout(Duration::from_secs(15))
                            .send()
                            .await
                        {
                            Ok(resp) if resp.status().is_success() => {
                                let was_conn = connected_c.swap(true, Ordering::Relaxed);
                                if let Ok(mut e) = err_c.write() {
                                    *e = None;
                                }
                                if !was_conn {
                                    state_c.broadcast_and_notify(
                                        FlowWsMessage::DevicePaired { device_name: "Cloudflare Relay".into() },
                                        None,
                                    );
                                }
                                if let Ok(body) = resp.json::<CloudRelayListResp>().await {
                                    if body.seq > last_seq {
                                        last_seq = body.seq;
                                    }
                                    for row in body.items {
                                        if row.deleted {
                                            if state_c.storage.get_flow_item_by_id(&row.id).ok().flatten().is_some() {
                                                let _ = state_c.storage.delete_flow_item(&row.id);
                                                state_c.broadcast_and_notify(FlowWsMessage::ItemDeleted { id: row.id }, None);
                                            }
                                            continue;
                                        }
                                        let Ok(wire) = base64::engine::general_purpose::STANDARD.decode(row.enc_meta.trim()) else {
                                            continue;
                                        };
                                        let Ok(plain) = e2ee_decrypt_bytes(&creds.key_b64url, &wire) else {
                                            continue;
                                        };
                                        let Ok(meta) = serde_json::from_slice::<CloudPlainMeta>(&plain) else {
                                            continue;
                                        };

                                        if let Ok(Some(existing)) = state_c.storage.get_flow_item_by_id(&row.id) {
                                            if existing.pinned != row.pinned {
                                                let _ = state_c.storage.upsert_flow_item_from_cloud(&FlowItem {
                                                    pinned: row.pinned,
                                                    ..existing
                                                });
                                                state_c.broadcast_and_notify(
                                                    FlowWsMessage::ItemPinned { id: row.id, pinned: row.pinned },
                                                    None,
                                                );
                                            }
                                            continue;
                                        }

                                        let mut local_file_path: Option<String> = None;
                                        let mut actual_size = meta.file_size;
                                        if row.has_file {
                                            let f_url = format!("{}/r/{}/files/{}", relay_url, creds.room, row.id);
                                            if let Ok(fresp) = client
                                                .get(&f_url)
                                                .header("X-Flow-Auth", &creds.auth_token)
                                                .timeout(Duration::from_secs(180))
                                                .send()
                                                .await
                                            {
                                                if fresp.status().is_success() {
                                                    if let Ok(enc_bytes) = fresp.bytes().await {
                                                        if let Ok(dec_bytes) = e2ee_decrypt_bytes(&creds.key_b64url, &enc_bytes) {
                                                            let safe_name = sanitize_filename(
                                                                meta.file_name.as_deref().unwrap_or("file.bin"),
                                                            );
                                                            let dest = state_c
                                                                .storage
                                                                .flow_files_dir
                                                                .join(format!("{}_{}", row.id, safe_name));
                                                            if tokio::fs::write(&dest, &dec_bytes).await.is_ok() {
                                                                crate::safebrowsing::apply_mark_of_the_web(&dest, "luma-flow://cloud-relay");
                                                                actual_size = Some(dec_bytes.len() as u64);
                                                                local_file_path = Some(dest.to_string_lossy().to_string());
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }

                                        let item = FlowItem {
                                            id: row.id.clone(),
                                            kind: meta.kind.clone(),
                                            content: meta.content.clone(),
                                            title: meta.title.clone(),
                                            file_name: meta.file_name.clone(),
                                            file_path: local_file_path,
                                            file_size: actual_size,
                                            mime_type: meta.mime_type.clone(),
                                            sender_name: meta.sender_name.clone(),
                                            pinned: row.pinned,
                                            created_at: if meta.created_at > 0 { meta.created_at } else { row.created_at },
                                        };
                                        if let Ok(true) = state_c.storage.upsert_flow_item_from_cloud(&item) {
                                            let auto_open = if item.kind == "link"
                                                && state_c.auto_open_links.load(Ordering::Relaxed)
                                            {
                                                Some(item.content.clone())
                                            } else {
                                                None
                                            };
                                            state_c.broadcast_and_notify(
                                                FlowWsMessage::ItemAdded { item },
                                                auto_open,
                                            );
                                        }
                                    }
                                }
                            }
                            Ok(resp) => {
                                connected_c.store(false, Ordering::Relaxed);
                                if let Ok(mut e) = err_c.write() {
                                    *e = Some(format!("Cloudflare Relay HTTP {}", resp.status()));
                                }
                            }
                            Err(err) => {
                                connected_c.store(false, Ordering::Relaxed);
                                if let Ok(mut e) = err_c.write() {
                                    *e = Some(format!("Cloudflare Relay unreachable: {}", err));
                                }
                            }
                        }
                    }
                }
            }
        });

        Ok(clean)
    }

    pub async fn download_cloud_file_for_item(&self, item: &FlowItem) -> Result<PathBuf, String> {
        let relay_url = self
            .cloud_relay_url
            .read()
            .map(|g| g.clone())
            .unwrap_or_default();
        if relay_url.is_empty() {
            return Err("Cloudflare Relay is not configured".into());
        }
        let creds = self.state.storage.get_or_create_flow_cloud_creds()?;
        let f_url = format!("{}/r/{}/files/{}", relay_url, creds.room, item.id);
        let resp = self
            .http_client
            .get(&f_url)
            .header("X-Flow-Auth", &creds.auth_token)
            .timeout(Duration::from_secs(180))
            .send()
            .await
            .map_err(|e| format!("Failed to fetch Flow file from relay: {}", e))?;
        if !resp.status().is_success() {
            return Err(format!("Cloudflare Relay returned HTTP {}", resp.status()));
        }
        let enc_bytes = resp
            .bytes()
            .await
            .map_err(|e| format!("Failed to read Flow file stream: {}", e))?;
        let dec_bytes = e2ee_decrypt_bytes(&creds.key_b64url, &enc_bytes)?;
        let safe_name = sanitize_filename(item.file_name.as_deref().unwrap_or("file.bin"));
        let dest = self
            .state
            .storage
            .flow_files_dir
            .join(format!("{}_{}", item.id, safe_name));
        tokio::fs::write(&dest, &dec_bytes)
            .await
            .map_err(|e| format!("Failed to cache Flow file locally: {}", e))?;
        crate::safebrowsing::apply_mark_of_the_web(&dest, "luma-flow://cloud-relay");
        let dest_str = dest.to_string_lossy().to_string();
        let _ = self
            .state
            .storage
            .update_flow_item_file_path(&item.id, &dest_str, dec_bytes.len() as u64);
        Ok(dest)
    }

    pub fn push_item_to_cloud_bg(&self, item: FlowItem) {
        let relay_url = self.cloud_relay_url.read().map(|g| g.clone()).unwrap_or_default();
        if relay_url.is_empty() {
            return;
        }
        let Ok(creds) = self.state.storage.get_or_create_flow_cloud_creds() else {
            return;
        };
        let client = self.http_client.clone();
        let max_bytes = self.state.max_upload_bytes();
        let err_c = self.cloud_last_error.clone();
        tokio::spawn(async move {
            use base64::Engine as _;
            let mut has_file = false;
            if let Some(ref fp) = item.file_path {
                let plain_bytes = match tokio::fs::read(fp).await {
                    Ok(b) => b,
                    Err(e) => {
                        if let Ok(mut g) = err_c.write() {
                            *g = Some(format!("Flow file read failed: {}", e));
                        }
                        return;
                    }
                };
                if (plain_bytes.len() as u64) > max_bytes {
                    if let Ok(mut g) = err_c.write() {
                        *g = Some(format!(
                            "Flow file exceeds {} MB limit",
                            max_bytes / (1024 * 1024)
                        ));
                    }
                    return;
                }
                let enc_blob = match e2ee_encrypt_bytes(&creds.key_b64url, &plain_bytes) {
                    Ok(b) => b,
                    Err(e) => {
                        if let Ok(mut g) = err_c.write() {
                            *g = Some(format!("Flow file encryption failed: {}", e));
                        }
                        return;
                    }
                };

                let mut all_chunks_ok = true;
                for (idx, chunk) in enc_blob.chunks(CLOUD_UPLOAD_CHUNK_BYTES).enumerate() {
                    let c_url = format!(
                        "{}/r/{}/files/{}/chunks/{}",
                        relay_url, creds.room, item.id, idx
                    );
                    let mut chunk_ok = false;
                    let mut last_err = String::new();
                    for attempt in 0..3u64 {
                        match client
                            .put(&c_url)
                            .header("X-Flow-Auth", &creds.auth_token)
                            .header("Content-Type", "application/octet-stream")
                            .timeout(Duration::from_secs(90))
                            .body(chunk.to_vec())
                            .send()
                            .await
                        {
                            Ok(r) if r.status().is_success() => {
                                chunk_ok = true;
                                break;
                            }
                            Ok(r) => {
                                let st = r.status();
                                last_err = format!("Relay HTTP {} on chunk {}", st, idx);
                                if st.is_client_error() && st.as_u16() != 408 && st.as_u16() != 429 {
                                    break;
                                }
                            }
                            Err(e) => {
                                last_err = format!("Relay upload error on chunk {}: {}", idx, e);
                            }
                        }
                        tokio::time::sleep(Duration::from_millis(700 * (attempt + 1))).await;
                    }
                    if !chunk_ok {
                        all_chunks_ok = false;
                        if let Ok(mut g) = err_c.write() {
                            *g = Some(last_err);
                        }
                        break;
                    }
                }
                if !all_chunks_ok {
                    return;
                }
                has_file = true;
            }
            let meta = CloudPlainMeta {
                kind: item.kind.clone(),
                content: item.content.clone(),
                title: item.title.clone(),
                file_name: item.file_name.clone(),
                file_size: item.file_size,
                mime_type: item.mime_type.clone(),
                sender_name: item.sender_name.clone(),
                created_at: item.created_at,
            };
            let Ok(meta_json) = serde_json::to_vec(&meta) else {
                return;
            };
            let Ok(enc_meta_bytes) = e2ee_encrypt_bytes(&creds.key_b64url, &meta_json) else {
                return;
            };
            let enc_meta = base64::engine::general_purpose::STANDARD.encode(enc_meta_bytes);
            let url = format!("{}/r/{}/items", relay_url, creds.room);
            let _ = client
                .post(&url)
                .header("X-Flow-Auth", &creds.auth_token)
                .timeout(Duration::from_secs(20))
                .json(&serde_json::json!({
                    "id": item.id,
                    "created_at": item.created_at,
                    "pinned": item.pinned,
                    "enc_meta": enc_meta,
                    "has_file": has_file,
                }))
                .send()
                .await;
        });
    }

    pub fn push_pin_to_cloud_bg(&self, id: String) {
        let relay_url = self.cloud_relay_url.read().map(|g| g.clone()).unwrap_or_default();
        if relay_url.is_empty() {
            return;
        }
        let Ok(creds) = self.state.storage.get_or_create_flow_cloud_creds() else {
            return;
        };
        let client = self.http_client.clone();
        tokio::spawn(async move {
            let url = format!("{}/r/{}/items/{}/pin", relay_url, creds.room, id);
            let _ = client.post(&url).header("X-Flow-Auth", &creds.auth_token).send().await;
        });
    }

    pub fn push_delete_to_cloud_bg(&self, id: String) {
        let relay_url = self.cloud_relay_url.read().map(|g| g.clone()).unwrap_or_default();
        if relay_url.is_empty() {
            return;
        }
        let Ok(creds) = self.state.storage.get_or_create_flow_cloud_creds() else {
            return;
        };
        let client = self.http_client.clone();
        tokio::spawn(async move {
            let url = format!("{}/r/{}/items/{}", relay_url, creds.room, id);
            let _ = client.delete(&url).header("X-Flow-Auth", &creds.auth_token).send().await;
        });
    }

    pub fn push_clear_to_cloud_bg(&self) {
        let relay_url = self.cloud_relay_url.read().map(|g| g.clone()).unwrap_or_default();
        if relay_url.is_empty() {
            return;
        }
        let Ok(creds) = self.state.storage.get_or_create_flow_cloud_creds() else {
            return;
        };
        let client = self.http_client.clone();
        tokio::spawn(async move {
            let url = format!("{}/r/{}/clear", relay_url, creds.room);
            let _ = client.post(&url).header("X-Flow-Auth", &creds.auth_token).send().await;
        });
    }
}

pub fn render_qr_svg(data: &str) -> String {
    match QrCode::new(data.as_bytes()) {
        Ok(code) => code
            .render::<svg::Color>()
            .min_dimensions(180, 180)
            .dark_color(svg::Color("#0b1020"))
            .light_color(svg::Color("#ffffff"))
            .quiet_zone(true)
            .build(),
        Err(_) => String::new(),
    }
}

fn detect_mime_and_kind(safe_name: &str, head: &[u8]) -> (String, String) {
    let mut mime = mime_guess::from_path(safe_name)
        .first_or_octet_stream()
        .to_string();
    if mime == "application/octet-stream" {
        if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
            mime = "image/jpeg".into();
        } else if head.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
            mime = "image/png".into();
        } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
            mime = "image/gif".into();
        } else if head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP" {
            mime = "image/webp".into();
        } else if head.len() >= 12 && &head[4..8] == b"ftyp" {
            let brand = &head[8..12];
            if matches!(brand, b"heic" | b"heix" | b"hevc" | b"hevx" | b"mif1" | b"msf1") {
                mime = "image/heic".into();
            } else if matches!(brand, b"avif" | b"avis") {
                mime = "image/avif".into();
            }
        }
    }
    let kind = if mime.starts_with("image/") {
        "image"
    } else {
        "file"
    }
    .to_string();
    (mime, kind)
}

pub fn unique_download_path(dir: &Path, filename: &str) -> PathBuf {
    let safe = sanitize_filename(filename);
    let candidate = dir.join(&safe);
    if !candidate.exists() {
        return candidate;
    }
    let p = Path::new(&safe);
    let stem = p
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("file");
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
    for n in 1..10_000u32 {
        let name = if ext.is_empty() {
            format!("{} ({})", stem, n)
        } else {
            format!("{} ({}).{}", stem, n, ext)
        };
        let next = dir.join(name);
        if !next.exists() {
            return next;
        }
    }
    dir.join(format!("{}_{}", &Uuid::new_v4().to_string()[..8], safe))
}

pub fn sanitize_filename(name: &str) -> String {
    let base = std::path::Path::new(name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file.bin");
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "file.bin".into()
    } else {
        trimmed.chars().take(120).collect()
    }
}

pub fn normalize_cloud_relay_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return String::new();
    }
    let https_prefix = concat!("https", "://");
    let http_prefix = concat!("http", "://");
    let candidate = if trimmed.starts_with(https_prefix) || trimmed.starts_with(http_prefix) {
        trimmed.to_string()
    } else {
        format!("{}{}", https_prefix, trimmed)
    };
    match url::Url::parse(&candidate) {
        Ok(u) if u.scheme() == "https" && u.host_str().is_some() => {
            format!(
                "{}{}{}",
                https_prefix,
                u.host_str().unwrap_or(""),
                u.port().map(|p| format!(":{}", p)).unwrap_or_default()
            )
        }
        _ => String::new(),
    }
}

pub fn e2ee_encrypt_bytes(key_b64url: &str, plaintext: &[u8]) -> Result<Vec<u8>, String> {
    use aes_gcm::aead::{Aead, KeyInit};
    use aes_gcm::{Aes256Gcm, Nonce};
    use base64::Engine as _;
    use rand::RngCore;

    let key_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(key_b64url.trim())
        .map_err(|e| format!("Invalid cloud key: {}", e))?;
    if key_bytes.len() != 32 {
        return Err("Cloud key must be 32 bytes".into());
    }
    let cipher = Aes256Gcm::new_from_slice(&key_bytes).map_err(|e| e.to_string())?;
    let mut nonce_bytes = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut nonce_bytes);
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), plaintext)
        .map_err(|_| "AES-GCM encrypt failed".to_string())?;
    let mut out = Vec::with_capacity(12 + ct.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ct);
    Ok(out)
}

pub fn e2ee_decrypt_bytes(key_b64url: &str, wire: &[u8]) -> Result<Vec<u8>, String> {
    use aes_gcm::aead::{Aead, KeyInit};
    use aes_gcm::{Aes256Gcm, Nonce};
    use base64::Engine as _;

    if wire.len() < 28 {
        return Err("Ciphertext too short".into());
    }
    let key_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(key_b64url.trim())
        .map_err(|e| format!("Invalid cloud key: {}", e))?;
    if key_bytes.len() != 32 {
        return Err("Cloud key must be 32 bytes".into());
    }
    let cipher = Aes256Gcm::new_from_slice(&key_bytes).map_err(|e| e.to_string())?;
    cipher
        .decrypt(Nonce::from_slice(&wire[..12]), &wire[12..])
        .map_err(|_| "AES-GCM decrypt failed".to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CloudPlainMeta {
    kind: String,
    content: String,
    title: Option<String>,
    file_name: Option<String>,
    file_size: Option<u64>,
    mime_type: Option<String>,
    sender_name: String,
    created_at: i64,
}

#[derive(Debug, Deserialize)]
struct CloudRelayItemRow {
    id: String,
    #[allow(dead_code)]
    seq: i64,
    created_at: i64,
    pinned: bool,
    deleted: bool,
    enc_meta: String,
    has_file: bool,
}

#[derive(Debug, Deserialize)]
struct CloudRelayListResp {
    seq: i64,
    items: Vec<CloudRelayItemRow>,
}

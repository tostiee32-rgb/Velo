use crate::models::{BrowserSettings, FlowDevicePublic, FlowInterface, FlowItem, FlowStatus};
use crate::storage::Storage;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, Request, State};
use axum::middleware::{self, Next};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use qrcode::render::svg;
use qrcode::QrCode;
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use tokio::sync::{broadcast, oneshot, Mutex};
use std::time::{Duration, Instant};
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
    pub pair_code: RwLock<String>,
    pub tx: broadcast::Sender<FlowWsMessage>,
    pub connected_clients: AtomicUsize,
    pub max_upload_mb: RwLock<u64>,
    pub auto_open_links: AtomicBool,
    pub on_event: RwLock<Option<FlowEventCallback>>,
    pub pair_failures: Mutex<Vec<Instant>>,
    pub allowed_tunnel_host: RwLock<Option<String>>,
}

impl FlowServerState {
    pub fn new(storage: Arc<Storage>, settings: &BrowserSettings) -> Arc<Self> {
        let (tx, _) = broadcast::channel(128);
        Arc::new(Self {
            storage,
            pair_code: RwLock::new(generate_pair_code()),
            tx,
            connected_clients: AtomicUsize::new(0),
            max_upload_mb: RwLock::new(settings.flow_max_upload_mb.max(1)),
            auto_open_links: AtomicBool::new(settings.flow_auto_open_links),
            on_event: RwLock::new(None),
            pair_failures: Mutex::new(Vec::new()),
            allowed_tunnel_host: RwLock::new(None),
        })
    }

    pub fn set_event_callback(&self, cb: FlowEventCallback) {
        if let Ok(mut guard) = self.on_event.write() {
            *guard = Some(cb);
        }
    }

    pub fn update_settings(&self, settings: &BrowserSettings) {
        if let Ok(mut guard) = self.max_upload_mb.write() {
            *guard = settings.flow_max_upload_mb.max(1);
        }
        self.auto_open_links
            .store(settings.flow_auto_open_links, Ordering::Relaxed);
    }

    pub fn regenerate_pair_code(&self) -> String {
        let code = generate_pair_code();
        if let Ok(mut guard) = self.pair_code.write() {
            *guard = code.clone();
        }
        code
    }

    pub fn current_pair_code(&self) -> String {
        self.pair_code
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "000000".into())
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
            if let Some(fp) = &item.file_path {
                let _ = std::fs::remove_file(fp);
            }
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

    pub fn save_uploaded_bytes(
        &self,
        orig_filename: &str,
        bytes: &[u8],
        sender_name: String,
    ) -> Result<FlowItem, String> {
        let max_bytes = self
            .max_upload_mb
            .read()
            .map(|v| *v * 1024 * 1024)
            .unwrap_or(50 * 1024 * 1024);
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
        crate::safebrowsing::apply_mark_of_the_web(&dest_path, "velo-flow://lan-upload");

        let mut mime = mime_guess::from_path(&safe_name)
            .first_or_octet_stream()
            .to_string();
        if mime == "application/octet-stream" {
            if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
                mime = "image/jpeg".into();
            } else if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
                mime = "image/png".into();
            } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
                mime = "image/gif".into();
            } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
                mime = "image/webp".into();
            } else if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
                let brand = &bytes[8..12];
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
    shutdown_tx: Mutex<Option<oneshot::Sender<()>>>,
    running: AtomicBool,
    active_port: RwLock<u16>,
    bind_ip_pref: RwLock<String>,
    tunnel_child: std::sync::Mutex<Option<std::process::Child>>,
    tunnel_url: RwLock<Option<String>>,
}

impl FlowManager {
    pub fn new(storage: Arc<Storage>, settings: &BrowserSettings) -> Self {
        Self {
            state: FlowServerState::new(storage, settings),
            shutdown_tx: Mutex::new(None),
            running: AtomicBool::new(false),
            active_port: RwLock::new(settings.flow_port),
            bind_ip_pref: RwLock::new(settings.flow_bind_ip.clone()),
            tunnel_child: std::sync::Mutex::new(None),
            tunnel_url: RwLock::new(None),
        }
    }

    pub async fn start(&self, port: u16, bind_ip_pref: String) -> Result<u16, String> {
        self.stop().await;

        if let Ok(mut guard) = self.bind_ip_pref.write() {
            *guard = bind_ip_pref;
        }

        let listener = match tokio::net::TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], port)))
            .await
        {
            Ok(l) => l,
            Err(_) => tokio::net::TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], 0)))
                .await
                .map_err(|e| format!("Flow server bind failed: {}", e))?,
        };

        let bound_port = listener.local_addr().map(|a| a.port()).unwrap_or(port);

        if let Ok(mut guard) = self.active_port.write() {
            *guard = bound_port;
        }

        let app = build_router(self.state.clone());
        let (tx, rx) = oneshot::channel::<()>();
        {
            let mut guard = self.shutdown_tx.lock().await;
            *guard = Some(tx);
        }
        self.running.store(true, Ordering::SeqCst);

        tokio::spawn(async move {
            let server = axum::serve(listener, app).with_graceful_shutdown(async {
                let _ = rx.await;
            });
            let _ = server.await;
        });

        Ok(bound_port)
    }

    pub fn stop_tunnel_sync(&self) {
        if let Ok(mut guard) = self.tunnel_child.lock() {
            if let Some(mut child) = guard.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        if let Ok(mut u) = self.tunnel_url.write() {
            *u = None;
        }
        if let Ok(mut h) = self.state.allowed_tunnel_host.write() {
            *h = None;
        }
    }

    fn is_tunnel_alive(&self) -> bool {
        let alive = if let Ok(mut guard) = self.tunnel_child.lock() {
            if let Some(ref mut child) = *guard {
                matches!(child.try_wait(), Ok(None))
            } else {
                false
            }
        } else {
            false
        };
        if !alive {
            if let Ok(mut u) = self.tunnel_url.write() {
                *u = None;
            }
            if let Ok(mut h) = self.state.allowed_tunnel_host.write() {
                *h = None;
            }
        }
        alive
    }

    pub fn start_anywhere_tunnel_blocking(&self) -> Result<String, String> {
        if !self.running.load(Ordering::SeqCst) {
            return Err("Start the Velo Flow server first.".into());
        }
        self.stop_tunnel_sync();
        let port = self.active_port();
        let (child, public_url, public_host) = spawn_https_tunnel_for_port(port)?;
        if let Ok(mut g) = self.tunnel_child.lock() {
            *g = Some(child);
        }
        if let Ok(mut u) = self.tunnel_url.write() {
            *u = Some(public_url.clone());
        }
        if let Ok(mut h) = self.state.allowed_tunnel_host.write() {
            *h = Some(public_host);
        }
        Ok(public_url)
    }

    pub async fn stop(&self) {
        self.stop_tunnel_sync();
        let mut guard = self.shutdown_tx.lock().await;
        if let Some(tx) = guard.take() {
            let _ = tx.send(());
        }
        self.running.store(false, Ordering::SeqCst);
    }

    pub fn set_bind_ip(&self, ip_pref: String) {
        if let Ok(mut guard) = self.bind_ip_pref.write() {
            *guard = ip_pref;
        }
    }

    pub fn active_port(&self) -> u16 {
        self.active_port.read().map(|p| *p).unwrap_or(47832)
    }

    pub fn status(&self) -> FlowStatus {
        let interfaces = discover_lan_interfaces();
        let vpn_detected = interfaces.iter().any(|i| i.is_virtual);
        let ips: Vec<String> = interfaces.iter().map(|i| i.ip.clone()).collect();
        let pref = self
            .bind_ip_pref
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "auto".into());
        let selected_ip = if pref != "auto" && ips.contains(&pref) {
            pref
        } else {
            ips.first().cloned().unwrap_or_else(|| "127.0.0.1".into())
        };
        let port = self.active_port();
        let pair_code = self.state.current_pair_code();
        let tunnel_active = self.is_tunnel_alive();
        let tunnel_url = if tunnel_active {
            self.tunnel_url.read().ok().and_then(|g| g.clone())
        } else {
            None
        };
        let pair_url = if let Some(ref tu) = tunnel_url {
            format!("{}/?pair={}", tu.trim_end_matches('/'), pair_code)
        } else {
            format!("{}://{}:{}/?pair={}", "http", selected_ip, port, pair_code)
        };
        let qr_svg = render_qr_svg(&pair_url);
        let firewall_ok = check_flow_firewall_allowed(port);
        let devices = self
            .state
            .storage
            .list_flow_devices()
            .unwrap_or_default()
            .into_iter()
            .map(|d| FlowDevicePublic {
                id: d.id,
                name: d.name,
                paired_at: d.paired_at,
                last_seen: d.last_seen,
            })
            .collect();

        FlowStatus {
            running: self.running.load(Ordering::SeqCst),
            port,
            selected_ip,
            available_ips: ips,
            interfaces,
            firewall_ok,
            pair_url,
            pair_code,
            qr_svg,
            connected_clients: self.state.connected_clients.load(Ordering::Relaxed),
            devices,
            vpn_detected,
            tunnel_active,
            tunnel_url,
        }
    }
}

pub fn is_valid_flow_host_header(raw_host: &str) -> bool {
    let trimmed = raw_host.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return false;
    }
    let host_only = if trimmed.starts_with('[') {
        match trimmed.find(']') {
            Some(end) => &trimmed[1..end],
            None => return false,
        }
    } else {
        trimmed.split(':').next().unwrap_or("")
    };
    if host_only.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host_only.parse::<std::net::IpAddr>().is_ok()
}

pub fn is_valid_flow_origin_header(origin: &str, host_header: &str) -> bool {
    let Ok(parsed) = url::Url::parse(origin.trim()) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let Some(origin_host) = parsed.host_str() else {
        return false;
    };
    let Some(origin_port) = parsed.port_or_known_default() else {
        return false;
    };

    let h_trim = host_header.trim();
    if h_trim.is_empty() {
        return false;
    }
    let (hdr_host, hdr_port) = if h_trim.starts_with('[') {
        let Some(end) = h_trim.find(']') else {
            return false;
        };
        let host_part = &h_trim[..=end];
        let rest = &h_trim[end + 1..];
        let port = if let Some(p_str) = rest.strip_prefix(':') {
            match p_str.parse::<u16>() {
                Ok(p) => p,
                Err(_) => return false,
            }
        } else if rest.is_empty() {
            if parsed.scheme() == "https" { 443 } else { 80 }
        } else {
            return false;
        };
        (host_part, port)
    } else if let Some((h, p_str)) = h_trim.rsplit_once(':') {
        let Ok(port) = p_str.parse::<u16>() else {
            return false;
        };
        (h, port)
    } else {
        (h_trim, if parsed.scheme() == "https" { 443 } else { 80 })
    };

    origin_host.eq_ignore_ascii_case(hdr_host) && origin_port == hdr_port
}

pub fn is_valid_flow_host_with_tunnel(raw_host: &str, allowed_tunnel_host: Option<&str>) -> bool {
    if is_valid_flow_host_header(raw_host) {
        return true;
    }
    if let Some(allowed) = allowed_tunnel_host {
        let a = allowed.trim().to_ascii_lowercase();
        let h_only = raw_host
            .trim()
            .split(':')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if !a.is_empty() && h_only == a {
            return true;
        }
    }
    false
}

async fn flow_security_middleware(
    State(state): State<Arc<FlowServerState>>,
    req: Request,
    next: Next,
) -> Response {
    let host_hdr = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    let tunnel_host = state
        .allowed_tunnel_host
        .read()
        .ok()
        .and_then(|g| g.clone());

    if let Some(ref h) = host_hdr {
        if !is_valid_flow_host_with_tunnel(h, tunnel_host.as_deref()) {
            return (StatusCode::FORBIDDEN, "Blocked invalid Host header").into_response();
        }
    }

    if let Some(origin) = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
    {
        let h = host_hdr.as_deref().unwrap_or("");
        let tunnel_origin_ok = tunnel_host
            .as_deref()
            .and_then(|th| {
                let parsed = url::Url::parse(origin.trim()).ok()?;
                let oh = parsed.host_str()?;
                Some(parsed.scheme() == "https" && oh.eq_ignore_ascii_case(th.trim()))
            })
            .unwrap_or(false);
        if !tunnel_origin_ok && !is_valid_flow_origin_header(origin, h) {
            return (StatusCode::FORBIDDEN, "Blocked cross-origin request").into_response();
        }
    }

    let is_root_html = req.uri().path() == "/";
    let mut resp = next.run(req).await;
    let headers = resp.headers_mut();
    headers
        .entry(header::X_CONTENT_TYPE_OPTIONS)
        .or_insert_with(|| header::HeaderValue::from_static("nosniff"));
    headers
        .entry(header::X_FRAME_OPTIONS)
        .or_insert_with(|| header::HeaderValue::from_static("DENY"));
    headers
        .entry(header::REFERRER_POLICY)
        .or_insert_with(|| header::HeaderValue::from_static("no-referrer"));
    if is_root_html {
        headers.entry(header::CONTENT_SECURITY_POLICY).or_insert_with(|| {
            header::HeaderValue::from_static(
                "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self' ws: wss:; worker-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'",
            )
        });
    }
    resp
}

pub fn build_router(state: Arc<FlowServerState>) -> Router {
    Router::new()
        .route("/", get(serve_mobile_pwa))
        .route("/sw.js", get(serve_pwa_sw))
        .route("/manifest.webmanifest", get(serve_pwa_manifest))
        .route("/apple-touch-icon.png", get(serve_pwa_icon))
        .route("/icon-256.png", get(serve_pwa_icon))
        .route("/api/ping", get(api_ping))
        .route("/api/pair", post(api_pair))
        .route("/api/items", get(api_list_items).post(api_add_item))
        .route("/api/share", get(api_share_get).post(api_share_post))
        .route("/api/items/:id", delete(api_delete_item))
        .route("/api/items/:id/pin", post(api_pin_item))
        .route("/api/upload", post(api_upload_file))
        .route("/api/files/:id", get(api_download_file))
        .route("/ws", get(ws_handler))
        .layer(middleware::from_fn_with_state(state.clone(), flow_security_middleware))
        .layer(DefaultBodyLimit::max(100 * 1024 * 1024))
        .with_state(state)
}

#[derive(Deserialize)]
struct PairRequest {
    code: String,
    device_name: Option<String>,
}

#[derive(Serialize)]
struct PairResponse {
    token: String,
    device_id: String,
    device_name: String,
}

#[derive(Deserialize)]
struct AddItemRequest {
    content: String,
    title: Option<String>,
}

#[derive(Deserialize)]
struct TokenQuery {
    token: Option<String>,
}

async fn api_ping() -> impl IntoResponse {
    Json(serde_json::json!({ "ok": true, "service": "velo-flow", "version": "1.0.0", "uiVersion": "5" }))
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

async fn api_pair(
    State(state): State<Arc<FlowServerState>>,
    Json(req): Json<PairRequest>,
) -> Response {
    {
        let mut fails = state.pair_failures.lock().await;
        let now = Instant::now();
        fails.retain(|t| now.duration_since(*t) < Duration::from_secs(60));
        if fails.len() >= 5 {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(serde_json::json!({ "error": "Too many failed pairing attempts. Try again in 1 minute." })),
            )
                .into_response();
        }
    }

    let expected = state.current_pair_code();
    let supplied = req.code.trim();
    if !constant_time_eq(supplied.as_bytes(), expected.as_bytes()) {
        let mut fails = state.pair_failures.lock().await;
        fails.push(Instant::now());
        if fails.len() >= 8 {
            state.regenerate_pair_code();
        }
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Invalid pairing code" })),
        )
            .into_response();
    }
    {
        let mut fails = state.pair_failures.lock().await;
        fails.clear();
    }
    let name: String = req
        .device_name
        .unwrap_or_else(|| "Mobile Device".into())
        .trim()
        .chars()
        .take(64)
        .collect();
    let name = if name.is_empty() { "Mobile Device".into() } else { name };
    match state.storage.register_flow_device(&name) {
        Ok(dev) => {
            state.broadcast_and_notify(
                FlowWsMessage::DevicePaired {
                    device_name: dev.name.clone(),
                },
                None,
            );
            (
                StatusCode::OK,
                Json(PairResponse {
                    token: dev.token,
                    device_id: dev.id,
                    device_name: dev.name,
                }),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

fn extract_bearer_token(headers: &HeaderMap, query: Option<&TokenQuery>) -> Option<String> {
    if let Some(auth) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        if let Some(tok) = auth.strip_prefix("Bearer ") {
            return Some(tok.trim().to_string());
        }
    }
    query.and_then(|q| q.token.clone()).filter(|t| !t.is_empty())
}

async fn api_list_items(
    State(state): State<Arc<FlowServerState>>,
    headers: HeaderMap,
    Query(q): Query<TokenQuery>,
) -> Response {
    let Some(token) = extract_bearer_token(&headers, Some(&q)) else {
        return (StatusCode::UNAUTHORIZED, "Missing token").into_response();
    };
    if state.storage.verify_flow_token(&token).is_none() {
        return (StatusCode::UNAUTHORIZED, "Invalid token").into_response();
    }
    match state.storage.get_flow_items(60) {
        Ok(items) => Json(items).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

async fn api_add_item(
    State(state): State<Arc<FlowServerState>>,
    headers: HeaderMap,
    Json(req): Json<AddItemRequest>,
) -> Response {
    let Some(token) = extract_bearer_token(&headers, None) else {
        return (StatusCode::UNAUTHORIZED, "Missing token").into_response();
    };
    let Some(dev) = state.storage.verify_flow_token(&token) else {
        return (StatusCode::UNAUTHORIZED, "Invalid token").into_response();
    };
    match state.create_text_item(req.content, req.title, dev.name, true) {
        Ok(item) => (StatusCode::CREATED, Json(item)).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e).into_response(),
    }
}

async fn api_delete_item(
    State(state): State<Arc<FlowServerState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let Some(token) = extract_bearer_token(&headers, None) else {
        return (StatusCode::UNAUTHORIZED, "Missing token").into_response();
    };
    if state.storage.verify_flow_token(&token).is_none() {
        return (StatusCode::UNAUTHORIZED, "Invalid token").into_response();
    }
    match state.storage.delete_flow_item(&id) {
        Ok(_) => {
            state.broadcast_and_notify(FlowWsMessage::ItemDeleted { id }, None);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

async fn api_pin_item(
    State(state): State<Arc<FlowServerState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let Some(token) = extract_bearer_token(&headers, None) else {
        return (StatusCode::UNAUTHORIZED, "Missing token").into_response();
    };
    if state.storage.verify_flow_token(&token).is_none() {
        return (StatusCode::UNAUTHORIZED, "Invalid token").into_response();
    }
    match state.storage.toggle_pin_flow_item(&id) {
        Ok(pinned) => {
            state.broadcast_and_notify(FlowWsMessage::ItemPinned { id, pinned }, None);
            Json(serde_json::json!({ "pinned": pinned })).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

async fn api_upload_file(
    State(state): State<Arc<FlowServerState>>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> Response {
    let Some(token) = extract_bearer_token(&headers, None) else {
        return (StatusCode::UNAUTHORIZED, "Missing token").into_response();
    };
    let Some(dev) = state.storage.verify_flow_token(&token) else {
        return (StatusCode::UNAUTHORIZED, "Invalid token").into_response();
    };

    let max_bytes = state
        .max_upload_mb
        .read()
        .map(|v| *v * 1024 * 1024)
        .unwrap_or(50 * 1024 * 1024);
    let mut cumulative_bytes: u64 = 0;
    const MAX_FILES_PER_UPLOAD: usize = 10;

    let mut created_items = Vec::new();
    while let Ok(Some(field)) = multipart.next_field().await {
        if created_items.len() >= MAX_FILES_PER_UPLOAD {
            return (StatusCode::BAD_REQUEST, "Maximum 10 files per upload").into_response();
        }
        let filename = field
            .file_name()
            .map(|s| s.to_string())
            .unwrap_or_else(|| "upload.bin".into());
        match field.bytes().await {
            Ok(bytes) => {
                if bytes.is_empty() {
                    continue;
                }
                cumulative_bytes = cumulative_bytes.saturating_add(bytes.len() as u64);
                if cumulative_bytes > max_bytes {
                    return (
                        StatusCode::PAYLOAD_TOO_LARGE,
                        format!("Total upload exceeds {} MB limit", max_bytes / (1024 * 1024)),
                    )
                        .into_response();
                }
                match state.save_uploaded_bytes(&filename, &bytes, dev.name.clone()) {
                    Ok(item) => created_items.push(item),
                    Err(e) => return (StatusCode::BAD_REQUEST, e).into_response(),
                }
            }
            Err(e) => return (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
        }
    }

    if created_items.is_empty() {
        return (StatusCode::BAD_REQUEST, "No file received").into_response();
    }
    (StatusCode::CREATED, Json(created_items)).into_response()
}

async fn api_download_file(
    State(state): State<Arc<FlowServerState>>,
    headers: HeaderMap,
    Query(q): Query<TokenQuery>,
    Path(id): Path<String>,
) -> Response {
    let Some(token) = extract_bearer_token(&headers, Some(&q)) else {
        return (StatusCode::UNAUTHORIZED, "Missing token").into_response();
    };
    if state.storage.verify_flow_token(&token).is_none() {
        return (StatusCode::UNAUTHORIZED, "Invalid token").into_response();
    }
    let Ok(Some(item)) = state.storage.get_flow_item_by_id(&id) else {
        return (StatusCode::NOT_FOUND, "Not found").into_response();
    };
    let Some(file_path) = item.file_path else {
        return (StatusCode::NOT_FOUND, "No file attached").into_response();
    };
    let Ok(base_dir) = std::fs::canonicalize(&state.storage.flow_files_dir) else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "Flow storage unavailable").into_response();
    };
    let Ok(canon_p) = std::fs::canonicalize(&file_path) else {
        return (StatusCode::NOT_FOUND, "File missing on disk").into_response();
    };
    if !canon_p.starts_with(&base_dir) {
        return (StatusCode::FORBIDDEN, "Invalid file path").into_response();
    }
    let Ok(bytes) = tokio::fs::read(&canon_p).await else {
        return (StatusCode::NOT_FOUND, "File missing on disk").into_response();
    };
    let raw_mime = item
        .mime_type
        .unwrap_or_else(|| "application/octet-stream".into())
        .to_ascii_lowercase();
    let is_safe_raster = matches!(
        raw_mime.as_str(),
        "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/webp" | "image/avif" | "image/heic" | "image/heif"
    );
    let safe_mime = if is_safe_raster {
        raw_mime
    } else {
        "application/octet-stream".into()
    };
    let disp_kind = if is_safe_raster { "inline" } else { "attachment" };
    let fname = sanitize_filename(&item.file_name.unwrap_or_else(|| "download.bin".into()));
    (
        [
            (header::CONTENT_TYPE, safe_mime),
            (
                header::CONTENT_DISPOSITION,
                format!("{}; filename=\"{}\"", disp_kind, fname),
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; sandbox".to_string(),
            ),
            (
                header::CACHE_CONTROL,
                "private, max-age=604800, immutable".to_string(),
            ),
        ],
        bytes,
    )
        .into_response()
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<Arc<FlowServerState>>,
    Query(q): Query<TokenQuery>,
) -> Response {
    let Some(token) = q.token else {
        return (StatusCode::UNAUTHORIZED, "Missing token").into_response();
    };
    if state.storage.verify_flow_token(&token).is_none() {
        return (StatusCode::UNAUTHORIZED, "Invalid token").into_response();
    }
    if state.connected_clients.load(Ordering::Relaxed) >= 16 {
        return (StatusCode::TOO_MANY_REQUESTS, "Too many concurrent Flow connections").into_response();
    }
    ws.on_upgrade(move |socket| handle_ws(socket, state))
}

async fn handle_ws(socket: WebSocket, state: Arc<FlowServerState>) {
    state.connected_clients.fetch_add(1, Ordering::Relaxed);
    let mut rx = state.tx.subscribe();
    let (mut sender, mut receiver) = socket.split();

    if let Ok(items) = state.storage.get_flow_items(60) {
        if let Ok(text) = serde_json::to_string(&FlowWsMessage::Snapshot { items }) {
            let _ = sender.send(Message::Text(text)).await;
        }
    }

    let mut send_task = tokio::spawn(async move {
        let mut ping_iv = tokio::time::interval(Duration::from_secs(20));
        ping_iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        ping_iv.tick().await;
        loop {
            tokio::select! {
                res = rx.recv() => {
                    match res {
                        Ok(msg) => {
                            if let Ok(text) = serde_json::to_string(&msg) {
                                if sender.send(Message::Text(text)).await.is_err() {
                                    break;
                                }
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
                _ = ping_iv.tick() => {
                    if sender.send(Message::Ping(vec![1, 2, 3])).await.is_err() {
                        break;
                    }
                }
            }
        }
    });

    let mut recv_task = tokio::spawn(async move {
        while let Some(Ok(msg)) = receiver.next().await {
            if matches!(msg, Message::Close(_)) {
                break;
            }
        }
    });

    tokio::select! {
        _ = (&mut send_task) => recv_task.abort(),
        _ = (&mut recv_task) => send_task.abort(),
    }

    state.connected_clients.fetch_sub(1, Ordering::Relaxed);
}

fn generate_pair_code() -> String {
    let n: u32 = rand::thread_rng().gen_range(100_000..1_000_000);
    format!("{}", n)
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

fn is_virtual_adapter_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    const VIRTUAL_HINTS: &[&str] = &[
        "vethernet",
        "wsl",
        "hyper-v",
        "vmware",
        "vmnet",
        "virtualbox",
        "vbox",
        "docker",
        "br-",
        "veth",
        "tun",
        "tap",
        "wintun",
        "wireguard",
        "wg",
        "nord",
        "express",
        "windscribe",
        "proton",
        "mullvad",
        "warp",
        "cloudflare",
        "tailscale",
        "zerotier",
        "hamachi",
        "radmin",
        "openvpn",
        "cisco",
        "anyconnect",
        "bluetooth",
        "loopback",
        "npcap",
        "teredo",
        "isatap",
        "virtual",
        "pseudo",
        "aether",
        "sing-box",
        "singbox",
        "sing-tun",
        "xray",
        "v2ray",
        "nekoray",
        "nekobox",
        "hiddify",
        "clash",
        "mihomo",
        "sstap",
        "psiphon",
        "utun",
        "outline",
        "surfshark",
        "cyberghost",
        "adguard",
    ];
    VIRTUAL_HINTS.iter().any(|h| n.contains(h))
}

fn is_preferred_physical_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("wi-fi")
        || n.contains("wifi")
        || n.contains("wlan")
        || n.contains("wireless")
        || n.starts_with("en0")
        || n.starts_with("en1")
        || n.starts_with("wlp")
        || n.contains("ethernet")
        || n.starts_with("eth")
        || n.starts_with("enp")
}

fn is_virtual_subnet(v4: std::net::Ipv4Addr) -> bool {
    let o = v4.octets();
    // VirtualBox Host-Only (192.168.56.x), Windows ICS/Hotspot (192.168.137.x),
    // CGNAT/Tailscale/WARP (100.64.0.0/10), Benchmarking/VPN TUN (198.18.0.0/15)
    (o[0] == 192 && o[1] == 168 && (o[2] == 56 || o[2] == 137))
        || (o[0] == 100 && (o[1] >= 64 && o[1] <= 127))
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
}

fn probe_outbound_lan_ip() -> Option<String> {
    for target in ["192.168.1.1:80", "192.168.0.1:80", "10.0.0.1:80", "1.1.1.1:80"] {
        if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
            if sock.connect(target).is_ok() {
                if let Ok(std::net::SocketAddr::V4(addr)) = sock.local_addr() {
                    let ip = *addr.ip();
                    if !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified() && !is_virtual_subnet(ip) {
                        return Some(ip.to_string());
                    }
                }
            }
        }
    }
    None
}

pub fn discover_lan_interfaces() -> Vec<FlowInterface> {
    let probed = probe_outbound_lan_ip();
    let mut entries: Vec<(i32, FlowInterface)> = Vec::new();
    let mut seen_ips: std::collections::HashSet<String> = std::collections::HashSet::new();

    if let Ok(ifaces) = local_ip_address::list_afinet_netifas() {
        for (name, ip) in ifaces {
            if let std::net::IpAddr::V4(v4) = ip {
                if v4.is_loopback() || v4.is_link_local() || v4.is_unspecified() {
                    continue;
                }
                let ip_str = v4.to_string();
                if !seen_ips.insert(ip_str.clone()) {
                    continue;
                }
                let virt = is_virtual_adapter_name(&name) || is_virtual_subnet(v4);
                let phys = !virt && is_preferred_physical_name(&name);
                let is_private_192 = v4.octets()[0] == 192 && v4.octets()[1] == 168;
                let is_private_10 = v4.octets()[0] == 10;
                let is_private_172 = v4.octets()[0] == 172 && (16..=31).contains(&v4.octets()[1]);

                let mut score: i32 = 100;
                if virt {
                    score += 500;
                } else if phys {
                    score -= 60;
                }
                if is_private_192 {
                    score -= 35;
                } else if is_private_10 {
                    score -= 20;
                } else if is_private_172 {
                    score -= 5;
                } else {
                    score += 80;
                }
                if probed.as_deref() == Some(ip_str.as_str()) && !virt {
                    score -= 40;
                }
                let lower = name.to_ascii_lowercase();
                if !virt && (lower.contains("wi-fi") || lower.contains("wifi") || lower.contains("wlan")) {
                    score -= 10;
                }

                entries.push((
                    score,
                    FlowInterface {
                        name,
                        ip: ip_str,
                        is_virtual: virt,
                    },
                ));
            }
        }
    }

    entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.ip.cmp(&b.1.ip)));
    let mut out: Vec<FlowInterface> = entries.into_iter().map(|(_, i)| i).collect();

    if out.is_empty() {
        let fallback = probed
            .or_else(|| local_ip_address::local_ip().ok().map(|ip| ip.to_string()))
            .unwrap_or_else(|| "127.0.0.1".into());
        out.push(FlowInterface {
            name: "Local Network".into(),
            ip: fallback,
            is_virtual: false,
        });
    }
    out
}

pub fn discover_lan_ipv4s() -> Vec<String> {
    discover_lan_interfaces().into_iter().map(|i| i.ip).collect()
}

pub fn check_flow_firewall_allowed(_port: u16) -> bool {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let out = std::process::Command::new("netsh")
            .args(["advfirewall", "firewall", "show", "rule", "name=Velo Flow"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        if let Ok(o) = out {
            return o.status.success();
        }
        false
    }
    #[cfg(not(target_os = "windows"))]
    {
        true
    }
}

#[cfg(target_os = "windows")]
fn encode_ps_utf16le_base64(script: &str) -> String {
    use base64::Engine as _;
    let mut utf16_bytes = Vec::with_capacity(script.len() * 2);
    for unit in script.encode_utf16() {
        utf16_bytes.extend_from_slice(&unit.to_le_bytes());
    }
    base64::engine::general_purpose::STANDARD.encode(utf16_bytes)
}

pub fn add_flow_firewall_rule(port: u16) -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let exe = std::env::current_exe()
            .ok()
            .and_then(|p| std::fs::canonicalize(p).ok())
            .and_then(|p| p.to_str().map(|s| s.trim_start_matches(r"\\?\").to_string()))
            .filter(|s| !s.contains('\r') && !s.contains('\n'))
            .unwrap_or_default();
        let exe_escaped = exe.replace('\'', "''");
        let inner_ps = if !exe_escaped.is_empty() {
            format!(
                "& netsh advfirewall firewall delete rule name='Velo Flow' | Out-Null; \
                 & netsh advfirewall firewall add rule name='Velo Flow' dir=in action=allow program='{exe}' enable=yes profile=any; \
                 & netsh advfirewall firewall add rule name='Velo Flow' dir=in action=allow protocol=TCP localport={port} enable=yes profile=any",
                exe = exe_escaped,
                port = port
            )
        } else {
            format!(
                "& netsh advfirewall firewall delete rule name='Velo Flow' | Out-Null; \
                 & netsh advfirewall firewall add rule name='Velo Flow' dir=in action=allow protocol=TCP localport={port} enable=yes profile=any",
                port = port
            )
        };
        let encoded_inner = encode_ps_utf16le_base64(&inner_ps);
        let launcher_ps = format!(
            "Start-Process -FilePath 'powershell.exe' -Verb RunAs -Wait -WindowStyle Hidden -ArgumentList @('-NoProfile','-NonInteractive','-WindowStyle','Hidden','-EncodedCommand','{}')",
            encoded_inner
        );
        let encoded_launcher = encode_ps_utf16le_base64(&launcher_ps);

        let status = std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-EncodedCommand",
                &encoded_launcher,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|e| format!("Failed to request Windows Firewall approval: {}", e))?;

        if status.success() && check_flow_firewall_allowed(port) {
            Ok(format!("Windows Firewall now allows Velo Flow on port {}.", port))
        } else {
            Err("Firewall prompt was canceled or did not apply. Try again and click Yes on the UAC prompt.".into())
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(format!("No Windows Firewall rule needed on this OS (port {}).", port))
    }
}


pub fn extract_tunnel_https_url(line: &str) -> Option<(String, String)> {
    let clean = strip_ansi_codes(line);
    let prefix = format!("{}://", "https");
    for token in clean.split_whitespace() {
        let t = token.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | ')' | '(' | '<' | '>' | '|'));
        if !t.starts_with(&prefix) {
            continue;
        }
        let Ok(parsed) = url::Url::parse(t) else {
            continue;
        };
        let Some(host) = parsed.host_str() else {
            continue;
        };
        let hl = host.to_ascii_lowercase();
        let is_known_tunnel = hl.ends_with(".lhr.life")
            || hl.ends_with(".localhost.run")
            || hl.ends_with(".trycloudflare.com")
            || hl.ends_with(".pinggy.link")
            || hl.ends_with(".pinggy.io");
        if is_known_tunnel && !hl.starts_with("admin.") && !hl.starts_with("docs.") && hl != "localhost.run" {
            return Some((format!("{}://{}", "https", hl), hl));
        }
    }
    None
}

fn strip_ansi_codes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for nc in chars.by_ref() {
                    if nc.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn resolve_ssh_binary() -> String {
    #[cfg(target_os = "windows")]
    {
        let sys_ssh = r"C:\Windows\System32\OpenSSH\ssh.exe";
        if std::path::Path::new(sys_ssh).is_file() {
            return sys_ssh.to_string();
        }
    }
    "ssh".to_string()
}

fn null_known_hosts_path() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "NUL"
    }
    #[cfg(not(target_os = "windows"))]
    {
        "/dev/null"
    }
}

fn try_spawn_and_read_tunnel(
    program: &str,
    args: &[String],
    timeout_secs: u64,
) -> Result<(std::process::Child, String, String), String> {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start {}: {}", program, e))?;

    let (tx, rx) = std::sync::mpsc::channel::<(String, String)>();

    if let Some(stdout) = child.stdout.take() {
        let tx_out = tx.clone();
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines().map_while(Result::ok) {
                if let Some(found) = extract_tunnel_https_url(&line) {
                    let _ = tx_out.send(found);
                }
            }
        });
    }
    if let Some(stderr) = child.stderr.take() {
        let tx_err = tx.clone();
        std::thread::spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines().map_while(Result::ok) {
                if let Some(found) = extract_tunnel_https_url(&line) {
                    let _ = tx_err.send(found);
                }
            }
        });
    }
    drop(tx);

    match rx.recv_timeout(std::time::Duration::from_secs(timeout_secs)) {
        Ok((url, host)) => Ok((child, url, host)),
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(format!("{} timed out waiting for tunnel URL", program))
        }
    }
}

fn spawn_https_tunnel_for_port(port: u16) -> Result<(std::process::Child, String, String), String> {
    let loopback_url = format!("{}://{}:{}", "http", "127.0.0.1", port);
    let cf_args = vec![
        "tunnel".into(),
        "--no-autoupdate".into(),
        "--url".into(),
        loopback_url,
    ];
    if let Ok(res) = try_spawn_and_read_tunnel("cloudflared", &cf_args, 9) {
        return Ok(res);
    }

    let ssh_bin = resolve_ssh_binary();
    let null_kh = format!("UserKnownHostsFile={}", null_known_hosts_path());
    let local_fwd = format!("80:{}:{}", "127.0.0.1", port);

    let lhr_args = vec![
        "-T".into(),
        "-o".into(),
        "StrictHostKeyChecking=no".into(),
        "-o".into(),
        null_kh.clone(),
        "-o".into(),
        "BatchMode=yes".into(),
        "-o".into(),
        "ServerAliveInterval=25".into(),
        "-o".into(),
        "ConnectTimeout=8".into(),
        "-o".into(),
        "ExitOnForwardFailure=yes".into(),
        "-R".into(),
        local_fwd,
        "nokey@localhost.run".into(),
    ];
    if let Ok(res) = try_spawn_and_read_tunnel(&ssh_bin, &lhr_args, 11) {
        return Ok(res);
    }

    let pinggy_fwd = format!("0:{}:{}", "127.0.0.1", port);
    let pinggy_args = vec![
        "-p".into(),
        "443".into(),
        "-T".into(),
        "-o".into(),
        "StrictHostKeyChecking=no".into(),
        "-o".into(),
        null_kh,
        "-o".into(),
        "BatchMode=yes".into(),
        "-o".into(),
        "ServerAliveInterval=25".into(),
        "-o".into(),
        "ConnectTimeout=8".into(),
        "-o".into(),
        "ExitOnForwardFailure=yes".into(),
        "-R".into(),
        pinggy_fwd,
        "a.pinggy.io".into(),
    ];
    if let Ok(res) = try_spawn_and_read_tunnel(&ssh_bin, &pinggy_args, 11) {
        return Ok(res);
    }

    Err("Could not open an HTTPS tunnel (network/VPN blocked SSH or cloudflared). Try enabling 'Allow LAN traffic' in your VPN app or pausing VPN briefly.".into())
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

const VELO_ICON_PNG: &[u8] = include_bytes!("../icons/flow-icon.png");


#[derive(Deserialize)]
struct ShareQuery {
    token: Option<String>,
    text: Option<String>,
    url: Option<String>,
    title: Option<String>,
}

async fn api_share_get(
    State(state): State<Arc<FlowServerState>>,
    headers: HeaderMap,
    Query(q): Query<ShareQuery>,
) -> Response {
    let tok_q = TokenQuery { token: q.token.clone() };
    let Some(token) = extract_bearer_token(&headers, Some(&tok_q)) else {
        return (StatusCode::UNAUTHORIZED, "Missing token").into_response();
    };
    let Some(dev) = state.storage.verify_flow_token(&token) else {
        return (StatusCode::UNAUTHORIZED, "Invalid token").into_response();
    };
    let content = q.url.or(q.text).unwrap_or_default();
    if content.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, "Missing text or url parameter").into_response();
    }
    match state.create_text_item(content, q.title, dev.name, true) {
        Ok(item) => (StatusCode::OK, Json(serde_json::json!({ "ok": true, "item": item }))).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e).into_response(),
    }
}

async fn api_share_post(
    State(state): State<Arc<FlowServerState>>,
    headers: HeaderMap,
    Query(q): Query<ShareQuery>,
    body: String,
) -> Response {
    let tok_q = TokenQuery { token: q.token.clone() };
    let Some(token) = extract_bearer_token(&headers, Some(&tok_q)) else {
        return (StatusCode::UNAUTHORIZED, "Missing token").into_response();
    };
    let Some(dev) = state.storage.verify_flow_token(&token) else {
        return (StatusCode::UNAUTHORIZED, "Invalid token").into_response();
    };
    let trimmed = body.trim();
    let (content, title) = if let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed) {
        let c = v
            .get("content")
            .or_else(|| v.get("url"))
            .or_else(|| v.get("text"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let t = v.get("title").and_then(|x| x.as_str()).map(|s| s.to_string());
        (c, t.or(q.title))
    } else if !trimmed.is_empty() {
        (trimmed.to_string(), q.title)
    } else {
        (q.url.or(q.text).unwrap_or_default(), q.title)
    };
    if content.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, "Empty share payload").into_response();
    }
    match state.create_text_item(content, title, dev.name, true) {
        Ok(item) => (StatusCode::OK, Json(serde_json::json!({ "ok": true, "item": item }))).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e).into_response(),
    }
}

async fn serve_pwa_manifest(
    State(state): State<Arc<FlowServerState>>,
    Query(q): Query<TokenQuery>,
) -> Response {
    let start_url = if let Some(tok) = q.token.as_deref().filter(|t| !t.is_empty()) {
        if state.storage.verify_flow_token(tok).is_some() {
            let enc: String = url::form_urlencoded::byte_serialize(tok.as_bytes()).collect();
            format!("/?autologin={}", enc)
        } else {
            "/".to_string()
        }
    } else {
        "/".to_string()
    };
    let manifest = serde_json::json!({
        "name": "Velo Flow",
        "short_name": "Velo Flow",
        "description": "Cross-device sync companion for Velo Browser",
        "start_url": start_url,
        "scope": "/",
        "display": "standalone",
        "background_color": "#0c0c0f",
        "theme_color": "#0c0c0f",
        "icons": [
            {
                "src": "/icon-256.png",
                "sizes": "512x512",
                "type": "image/png",
                "purpose": "any maskable"
            }
        ]
    });
    (
        [
            (header::CONTENT_TYPE, "application/manifest+json; charset=utf-8"),
            (header::CACHE_CONTROL, "private, max-age=86400"),
        ],
        manifest.to_string(),
    )
        .into_response()
}

async fn serve_pwa_icon() -> Response {
    (
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        VELO_ICON_PNG,
    )
        .into_response()
}

const MOBILE_PWA_ETAG: &str = "\"velo-flow-chat-v5\"";

const MOBILE_FLOW_SW_JS: &str = r##"
const SHELL_CACHE = 'velo-flow-shell-v5';
const MEDIA_CACHE = 'velo-flow-media-v5';
const SHELL_URLS = ['/', '/icon-256.png', '/apple-touch-icon.png'];

self.addEventListener('install', (e) => {
  e.waitUntil(
    caches.open(SHELL_CACHE).then((c) => c.addAll(SHELL_URLS).catch(() => {})).then(() => self.skipWaiting())
  );
});

self.addEventListener('activate', (e) => {
  e.waitUntil(
    caches.keys()
      .then((keys) => Promise.all(keys.filter((k) => k !== SHELL_CACHE && k !== MEDIA_CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim())
  );
});

self.addEventListener('fetch', (e) => {
  const req = e.request;
  if (req.method !== 'GET') return;
  const url = new URL(req.url);
  if (url.origin !== self.location.origin) return;

  // 1. Instant Cache-First for App Shell (zero async e.waitUntil -> never throws InvalidStateError in iOS WebKit!)
  if (req.mode === 'navigate' || url.pathname === '/' || url.pathname === '/icon-256.png' || url.pathname === '/apple-touch-icon.png') {
    const cacheKey = req.mode === 'navigate' ? '/' : url.pathname;
    e.respondWith(
      caches.open(SHELL_CACHE).then((cache) =>
        cache.match(cacheKey).then((cached) => {
          if (cached) return cached;
          return fetch(req).then((resp) => {
            if (resp && resp.ok && resp.status === 200) {
              cache.put(cacheKey, resp.clone()).catch(() => {});
            }
            return resp;
          }).catch(() => new Response('Offline', { status: 503 }));
        })
      )
    );
    return;
  }

  // 2. Cache-First for immutable chat photos/files so reopening chat renders images instantaneously!
  if (url.pathname.startsWith('/api/files/')) {
    const mediaKey = url.pathname;
    e.respondWith(
      caches.open(MEDIA_CACHE).then((cache) =>
        cache.match(mediaKey).then((cached) => {
          if (cached) return cached;
          return fetch(req).then((resp) => {
            if (resp && resp.ok && resp.status === 200) {
              const ct = (resp.headers.get('content-type') || '').toLowerCase();
              if (ct.startsWith('image/')) {
                cache.put(mediaKey, resp.clone()).then(() =>
                  cache.keys().then((ks) => {
                    if (ks.length > 40) {
                      for (let i = 0; i < ks.length - 40; i++) cache.delete(ks[i]).catch(() => {});
                    }
                  })
                ).catch(() => {});
              }
            }
            return resp;
          });
        })
      )
    );
  }
});
"##;

async fn serve_pwa_sw() -> Response {
    (
        [
            (header::CONTENT_TYPE, "application/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=3600"),
            (header::HeaderName::from_static("service-worker-allowed"), "/"),
        ],
        MOBILE_FLOW_SW_JS,
    )
        .into_response()
}

async fn serve_mobile_pwa(headers: HeaderMap) -> Response {
    if let Some(inm) = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
    {
        if inm.trim() == MOBILE_PWA_ETAG {
            return (
                StatusCode::NOT_MODIFIED,
                [
                    (header::ETAG, MOBILE_PWA_ETAG),
                    (header::CACHE_CONTROL, "private, max-age=31536000, stale-while-revalidate=86400"),
                ],
            )
                .into_response();
        }
    }
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::ETAG, MOBILE_PWA_ETAG),
            (header::CACHE_CONTROL, "private, max-age=31536000, stale-while-revalidate=86400"),
        ],
        MOBILE_FLOW_PWA_HTML,
    )
        .into_response()
}

const MOBILE_FLOW_PWA_HTML: &str = r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8" />
<meta name="viewport" content="width=device-width, initial-scale=1, maximum-scale=1, user-scalable=no, viewport-fit=cover" />
<meta name="apple-mobile-web-app-capable" content="yes" />
<meta name="apple-mobile-web-app-status-bar-style" content="black-translucent" />
<meta name="apple-mobile-web-app-title" content="Velo Flow" />
<meta name="theme-color" content="#0b0c10" />
<link id="pwaManifest" rel="manifest" href="/manifest.webmanifest" />
<link rel="apple-touch-icon" href="/apple-touch-icon.png" />
<link rel="icon" type="image/png" href="/icon-256.png" />
<title>Velo Flow</title>
<style>
  :root {
    --bg: #0b0c10;
    --surface: #14161c;
    --surface-2: #1f222c;
    --bubble-in: #1d2029;
    --bubble-out: #2563eb;
    --border: rgba(255, 255, 255, 0.08);
    --border-strong: rgba(255, 255, 255, 0.14);
    --text: #f3f4f6;
    --muted: #8e93a2;
    --accent: #3b82f6;
    --danger: #ef4444;
    --success: #22c55e;
  }
  * { box-sizing: border-box; -webkit-tap-highlight-color: transparent; }
  html, body {
    margin: 0;
    padding: 0;
    width: 100%;
    height: 100%;
    overflow: hidden;
    overscroll-behavior: none;
    background: var(--bg);
    color: var(--text);
    font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI Variable", "Segoe UI", Roboto, sans-serif;
    -webkit-font-smoothing: antialiased;
  }
  .hidden { display: none !important; }

  /* Fixed viewport-locked shell so iOS keyboard & photo picker NEVER leave composer floating above bottom */
  #appShell {
    position: fixed;
    left: 0;
    right: 0;
    top: 0;
    height: 100dvh;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    background: var(--bg);
  }

  header {
    flex-shrink: 0;
    z-index: 20;
    padding: calc(10px + env(safe-area-inset-top)) 14px 10px;
    background: rgba(11, 12, 16, 0.9);
    backdrop-filter: blur(18px);
    -webkit-backdrop-filter: blur(18px);
    border-bottom: 1px solid var(--border);
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 8px;
    font-weight: 650;
    font-size: 16px;
    letter-spacing: -0.02em;
    min-width: 0;
  }
  .status-pill {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 11px;
    font-weight: 500;
    color: var(--muted);
    background: var(--surface);
    border: 1px solid var(--border);
    padding: 3px 8px;
    border-radius: 99px;
    cursor: pointer;
    flex-shrink: 0;
  }
  .dot { width: 6px; height: 6px; border-radius: 50%; background: var(--muted); }
  .dot.live { background: var(--success); }
  .dot.err { background: var(--danger); }
  .hdr-actions { display: flex; gap: 6px; align-items: center; flex-shrink: 0; }

  #connBanner {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 8px 14px;
    background: rgba(239, 68, 68, 0.14);
    border-bottom: 1px solid rgba(239, 68, 68, 0.3);
    font-size: 12px;
    color: #fca5a5;
  }
  #connBanner.info {
    background: rgba(59, 130, 246, 0.14);
    border-bottom-color: rgba(59, 130, 246, 0.3);
    color: #93c5fd;
  }
  #connBanner button {
    padding: 5px 10px;
    font-size: 11.5px;
    border-radius: 8px;
    flex-shrink: 0;
  }

  main {
    flex: 1;
    min-height: 0;
    width: 100%;
    max-width: 680px;
    margin: 0 auto;
    overflow-y: auto;
    -webkit-overflow-scrolling: touch;
    overscroll-behavior-y: contain;
    padding: 12px 12px 14px;
    display: flex;
    flex-direction: column;
  }

  .card {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 14px;
    padding: 16px;
  }

  .pair-box {
    max-width: 390px;
    width: 100%;
    margin: auto;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .pair-box h2 { margin: 0; font-size: 19px; font-weight: 650; letter-spacing: -0.02em; }
  .pair-box p { margin: 0; color: var(--muted); font-size: 13.5px; line-height: 1.5; }

  input, textarea {
    width: 100%;
    background: var(--surface-2);
    border: 1px solid var(--border);
    color: var(--text);
    border-radius: 12px;
    padding: 10px 13px;
    font-size: 16px; /* 16px prevents iOS auto-zoom on focus! */
    outline: none;
    font-family: inherit;
    transition: border-color 0.14s ease;
  }
  input:focus, textarea:focus { border-color: var(--accent); }

  button {
    border: none;
    border-radius: 10px;
    padding: 10px 15px;
    font-size: 14px;
    font-weight: 600;
    cursor: pointer;
    font-family: inherit;
    background: var(--accent);
    color: #fff;
    transition: opacity 0.12s, transform 0.08s;
  }
  button:active { transform: scale(0.95); }
  button.ghost {
    background: var(--surface-2);
    color: var(--text);
    border: 1px solid var(--border);
    font-weight: 500;
  }
  button.danger {
    background: rgba(239, 68, 68, 0.14);
    color: #f87171;
    font-weight: 500;
  }
  button.icon-btn {
    width: 38px;
    height: 38px;
    padding: 0;
    border-radius: 50%;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
  }

  /* Chat Messages Feed */
  #itemsList {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-top: auto;
    padding-bottom: 2px;
  }
  .chat-row {
    display: flex;
    flex-direction: column;
    max-width: 82%;
    align-self: flex-start;
  }
  .chat-row.mine {
    align-self: flex-end;
    align-items: flex-end;
  }
  .chat-sender {
    font-size: 11px;
    color: var(--muted);
    margin: 0 10px 2px;
    display: flex;
    align-items: center;
    gap: 5px;
  }
  .chat-bubble {
    position: relative;
    background: var(--bubble-in);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 17px 17px 17px 5px;
    padding: 7px 11px 6px;
    font-size: 15px;
    line-height: 1.35;
    word-break: break-word;
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.18);
  }
  .chat-text {
    white-space: pre-wrap;
    margin: 0;
  }
  .chat-row.mine .chat-bubble {
    background: var(--bubble-out);
    color: #ffffff;
    border-color: transparent;
    border-radius: 17px 17px 5px 17px;
  }
  .chat-bubble.img-bubble {
    padding: 3px;
    overflow: hidden;
  }
  .chat-bubble.img-bubble img {
    display: block;
    max-width: 240px;
    width: 100%;
    max-height: 280px;
    min-height: 80px;
    object-fit: cover;
    border-radius: 14px;
    background: rgba(255, 255, 255, 0.04);
  }
  .chat-bubble.img-bubble .chat-time {
    padding: 3px 7px 2px;
  }
  .chat-bubble a {
    color: #93c5fd;
    text-decoration: underline;
    text-underline-offset: 2px;
    font-weight: 500;
  }
  .chat-row.mine .chat-bubble a {
    color: #e0f2fe;
  }
  .chat-link-sub {
    font-size: 11px;
    opacity: 0.72;
    margin-top: 1px;
    word-break: break-all;
  }
  .chat-file-row {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .chat-file-meta {
    font-size: 11px;
    opacity: 0.75;
    margin-top: 1px;
  }
  .chat-time {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 4px;
    font-size: 10px;
    line-height: 1;
    opacity: 0.66;
    margin-top: 3px;
    user-select: none;
  }
  .chat-pin-tag {
    font-size: 10px;
    padding: 1px 6px;
    border-radius: 99px;
    background: rgba(255, 255, 255, 0.14);
  }
  .chat-actions {
    display: none;
    gap: 5px;
    margin-top: 5px;
    flex-wrap: wrap;
  }
  .chat-row.show-actions .chat-actions {
    display: flex;
  }
  .chat-actions button {
    padding: 5px 10px;
    font-size: 11.5px;
    border-radius: 8px;
  }
  .chat-row.pending .chat-bubble {
    opacity: 0.72;
  }

  .composer {
    flex-shrink: 0;
    z-index: 25;
    background: rgba(11, 12, 16, 0.95);
    backdrop-filter: blur(18px);
    -webkit-backdrop-filter: blur(18px);
    border-top: 1px solid var(--border);
    padding: 6px 10px max(6px, calc(env(safe-area-inset-bottom) - 16px));
  }
  body.kb-open .composer {
    padding-top: 6px;
    padding-bottom: 6px;
  }
  .composer-inner {
    max-width: 680px;
    margin: 0 auto;
    display: flex;
    gap: 8px;
    align-items: flex-end;
  }
  .composer textarea {
    min-height: 36px;
    max-height: 112px;
    resize: none;
    border-radius: 19px;
    padding: 7px 13px;
    line-height: 1.32;
  }
  .attach-label {
    position: relative;
    overflow: hidden;
    width: 36px;
    height: 36px;
    border-radius: 50%;
    background: var(--surface-2);
    color: var(--text);
    border: 1px solid var(--border);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    cursor: pointer;
    -webkit-user-select: none;
    user-select: none;
  }
  .attach-label:active { transform: scale(0.94); }
  /* Direct native tap target layered inside + button: guarantees iOS opens Photo Library sheet 100% of the time! */
  #fileInput {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    opacity: 0;
    cursor: pointer;
    font-size: 40px;
    margin: 0;
    padding: 0;
    border: 0;
  }

  .empty {
    text-align: center;
    color: var(--muted);
    padding: 52px 20px;
    font-size: 14px;
    line-height: 1.6;
  }
  .share-guide { font-size: 13px; line-height: 1.55; color: var(--muted); margin-bottom: 12px; }
  .share-guide ol { margin: 8px 0 10px 18px; padding: 0; }
  .share-guide code {
    background: var(--surface-2);
    color: var(--text);
    padding: 3px 6px;
    border-radius: 6px;
    font-size: 11.5px;
    word-break: break-all;
    display: inline-block;
  }
</style>
</head>
<body>
<div id="appShell">
  <header>
    <div class="brand">
      <svg viewBox="0 -960 960 960" width="21" height="21" fill="currentColor" style="flex-shrink:0;display:block"><path d="M196-331q-20-36-28-72.5t-8-74.5q0-131 94.5-225.5T480-798h43l-39-39q-9-9-8.5-21t9.5-21q9-9 21-9t21 9l87 87q12 12 12 28t-12 28l-87 87q-9 9-21 9t-21-9q-9-9-9-21t9-21l37-37h-41q-107 0-183.5 76.5T220-478q0 29 5.5 55t13.5 49q5 14-.5 27.5T221-326q-10 4-19-1t-6-4Zm284 171q-131 0-225.5-94.5T160-480h43l-39 39q-9 9-21 8.5t-21-9.5q-9-9-9-21t9-21l87-87q12-12 28-12t28 12l87 87q9 9 9 21t-9 21q-9 9-21 9t-21-9l-37-37h41q107 0 183.5-76.5T740-482q0-29-5.5-55T721-586q-5-14 .5-27.5T739-634q10-4 19 1t6 4q20 36 28 72.5t8 74.5q0 131-94.5 225.5T480-160Z"/></svg>
      <span>Velo Flow</span>
      <span class="status-pill" id="statusPill" title="Tap to reconnect"><span class="dot" id="wsDot"></span><span id="wsLabel">Connecting</span></span>
    </div>
    <div class="hdr-actions">
      <button class="ghost hidden" id="iosHelpBtn" style="padding:5px 9px;font-size:12px">iOS Share</button>
      <button class="ghost hidden" id="unpairBtn" style="padding:5px 9px;font-size:12px">Unpair</button>
    </div>
  </header>

  <div id="connBanner" class="hidden">
    <span id="connBannerText"></span>
    <button id="connRetryBtn" class="ghost">Retry</button>
  </div>

  <main id="pairScreen" class="hidden">
    <div class="card pair-box">
      <h2>Connect to Velo Desktop</h2>
      <p>Enter the 6-digit pairing code shown in Velo Flow on your computer, or scan the QR code.</p>
      <input id="codeInput" placeholder="6-digit pairing code" inputmode="numeric" maxlength="6" autocomplete="one-time-code" />
      <input id="deviceInput" placeholder="Device name (e.g. iPhone)" />
      <button id="pairSubmit">Pair Device</button>
      <div id="pairErr" style="color:#f87171;font-size:13px"></div>
    </div>
  </main>

  <main id="feedScreen" class="hidden">
    <div id="iosShareCard" class="card share-guide hidden">
      <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:6px">
        <strong style="color:var(--text);font-size:14px">Add to iOS Share Sheet</strong>
        <button class="ghost" id="iosShareClose" style="padding:3px 9px;font-size:12px">&times;</button>
      </div>
      <div>Send links or text straight from Safari, YouTube, or Notes in one tap:</div>
      <ol>
        <li>Open Apple <strong>Shortcuts</strong> and tap <strong>+</strong>.</li>
        <li>Enable <strong>Show in Share Sheet</strong> (URLs &amp; Text).</li>
        <li>Add <strong>Get Contents of URL</strong>, paste the Share URL below, set Method to <strong>POST</strong>, Request Body to <strong>File</strong>, and pick <strong>Shortcut Input</strong>.</li>
      </ol>
      <div style="margin-bottom:10px"><code id="iosShareUrl"></code></div>
      <div style="display:flex;gap:8px;flex-wrap:wrap">
        <button id="copyShareUrlBtn" style="padding:7px 12px;font-size:12.5px">Copy Share URL</button>
        <button class="ghost" id="iosPwaHintBtn" style="padding:7px 12px;font-size:12.5px">Add to Home Screen</button>
      </div>
      <div id="iosPwaHint" class="hidden" style="margin-top:8px;font-size:12px">
        In Safari, tap <strong>Share</strong> &rarr; <strong>Add to Home Screen</strong> for a full-screen app icon.
      </div>
    </div>
    <div id="itemsList"></div>
  </main>

  <div id="composerBar" class="composer hidden">
    <div class="composer-inner">
      <label class="attach-label" id="attachBtn" title="Send photo or file">
        <svg viewBox="0 -960 960 960" width="20" height="20" fill="currentColor" style="pointer-events:none"><path d="M450-450H230q-12.75 0-21.38-8.63Q200-467.25 200-480q0-12.75 8.62-21.38Q217.25-510 230-510h220v-220q0-12.75 8.62-21.38Q467.25-760 480-760q12.75 0 21.37 8.62Q510-742.75 510-730v220h220q12.75 0 21.37 8.62Q760-492.75 760-480q0 12.75-8.63 21.37Q742.75-450 730-450H510v220q0 12.75-8.63 21.37Q492.75-200 480-200q-12.75 0-21.38-8.63Q450-217.25 450-230v-220Z"/></svg>
        <input type="file" id="fileInput" multiple />
      </label>
      <textarea id="msgInput" rows="1" placeholder="Message Velo Flow..."></textarea>
      <button class="icon-btn" id="sendBtn" type="button" title="Send" style="width:36px;height:36px">
        <svg viewBox="0 -960 960 960" width="18" height="18" fill="currentColor"><path d="M176-183q-20 8-38-3.5T120-220v-180l320-80-320-80v-180q0-22 18-33.5t38-3.5l616 260q25 11 25 37t-25 37L176-183Z"/></svg>
      </button>
    </div>
  </div>
</div>

<script>
const TOKEN_KEY = 'velo_flow_token';
const DEV_KEY = 'velo_flow_device_name';
const CACHE_KEY = 'velo_flow_items_cache_v2';
const $ = (id) => document.getElementById(id);

let token = localStorage.getItem(TOKEN_KEY) || '';
let myDeviceName = localStorage.getItem(DEV_KEY) || '';
let items = [];
try {
  const cached = localStorage.getItem(CACHE_KEY);
  if (cached) items = JSON.parse(cached) || [];
} catch (_) {}

let ws = null;
let reconnectTimer = null;
let reconnectAttempts = 0;
let gotSnapshot = false;
let fallbackTimer = null;
let activeActionRowId = null;

// Register Cache-First Service Worker so iOS Home Screen opens instantaneously (<50ms)
if ('serviceWorker' in navigator && window.isSecureContext) {
  navigator.serviceWorker.register('/sw.js', { scope: '/' }).catch(() => {});
}

function defaultDeviceName() {
  const ua = navigator.userAgent;
  if (/iPhone/.test(ua)) return 'iPhone';
  if (/iPad/.test(ua)) return 'iPad';
  if (/Android/.test(ua)) return 'Android';
  if (/CrOS/.test(ua)) return 'ChromeOS';
  return 'Web Companion';
}
if (!myDeviceName) myDeviceName = defaultDeviceName();
$('deviceInput').value = myDeviceName;

const isStandaloneApp = !!(window.navigator.standalone || (window.matchMedia && window.matchMedia('(display-mode: standalone)').matches));
function syncManifestToken() {
  if (isStandaloneApp) return;
  const link = $('pwaManifest');
  if (!link) return;
  link.setAttribute('href', token ? `/manifest.webmanifest?token=${encodeURIComponent(token)}` : '/manifest.webmanifest');
}
function saveItemsCache() {
  try { localStorage.setItem(CACHE_KEY, JSON.stringify((items || []).slice(0, 50))); } catch (_) {}
}
function showBanner(msg, isInfo = false) {
  const b = $('connBanner');
  if (!msg) { b.classList.add('hidden'); return; }
  $('connBannerText').textContent = msg;
  b.classList.toggle('info', !!isInfo);
  b.classList.remove('hidden');
}

// === iOS VisualViewport Lock (prevents composer floating above bottom after keyboard/photo sheet!) ===
let baseViewportH = window.innerHeight;
function syncViewport() {
  const shell = $('appShell');
  if (!shell) return;
  const vv = window.visualViewport;
  if (vv) {
    const h = Math.round(vv.height);
    const top = Math.max(0, Math.round(vv.offsetTop));
    if (h > baseViewportH) baseViewportH = h;
    shell.style.height = h + 'px';
    shell.style.top = top + 'px';
    const isKb = (baseViewportH - h) > 110;
    document.body.classList.toggle('kb-open', isKb);
    if (!isKb && window.scrollY !== 0) window.scrollTo(0, 0);
  } else {
    shell.style.height = window.innerHeight + 'px';
    shell.style.top = '0px';
  }
}
function resetViewportSnap() {
  window.scrollTo(0, 0);
  document.documentElement.scrollTop = 0;
  document.body.scrollTop = 0;
  syncViewport();
}
if (window.visualViewport) {
  window.visualViewport.addEventListener('resize', () => {
    syncViewport();
    scrollFeedToBottom(false);
  });
  window.visualViewport.addEventListener('scroll', syncViewport);
}
window.addEventListener('resize', syncViewport);
window.addEventListener('orientationchange', () => {
  baseViewportH = window.innerHeight;
  setTimeout(resetViewportSnap, 180);
});
syncViewport();

function scrollFeedToBottom(smooth = false) {
  const feed = $('feedScreen');
  if (!feed || feed.classList.contains('hidden')) return;
  requestAnimationFrame(() => {
    try {
      feed.scrollTo({ top: feed.scrollHeight, behavior: smooth ? 'smooth' : 'auto' });
    } catch (_) {
      feed.scrollTop = feed.scrollHeight;
    }
  });
}

async function pair(code, deviceName) {
  $('pairErr').textContent = '';
  const cleanName = (deviceName || defaultDeviceName()).trim() || defaultDeviceName();
  try {
    const res = await fetch('/api/pair', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ code: String(code).trim(), device_name: cleanName })
    });
    if (!res.ok) {
      const j = await res.json().catch(() => ({}));
      $('pairErr').textContent = j.error || 'Pairing failed. Check the 6-digit code.';
      return false;
    }
    const data = await res.json();
    token = data.token;
    myDeviceName = data.device_name || cleanName;
    localStorage.setItem(TOKEN_KEY, token);
    localStorage.setItem(DEV_KEY, myDeviceName);
    history.replaceState(null, '', '/');
    enterFeed();
    return true;
  } catch (e) {
    $('pairErr').textContent = 'Could not reach Velo Desktop. Check Wi-Fi or VPN tunnel.';
    return false;
  }
}

function enterPair() {
  if (reconnectTimer) { clearTimeout(reconnectTimer); reconnectTimer = null; }
  showBanner('');
  $('pairScreen').classList.remove('hidden');
  $('feedScreen').classList.add('hidden');
  $('composerBar').classList.add('hidden');
  $('unpairBtn').classList.add('hidden');
  $('iosHelpBtn').classList.add('hidden');
  $('iosShareCard').classList.add('hidden');
  $('wsDot').classList.remove('live', 'err');
  $('wsLabel').textContent = 'Not paired';
}

function enterFeed() {
  syncManifestToken();
  showBanner('');
  $('pairScreen').classList.add('hidden');
  $('feedScreen').classList.remove('hidden');
  $('composerBar').classList.remove('hidden');
  $('unpairBtn').classList.remove('hidden');
  $('iosHelpBtn').classList.remove('hidden');
  $('iosShareUrl').textContent = `${location.origin}/api/share?token=${encodeURIComponent(token)}`;
  if (items.length) renderItems(true, true);
  // Paint cached UI immediately before opening WebSocket so iOS dismisses splash screen in <50ms!
  requestAnimationFrame(() => reconnectNow());
  // Quietly check if Velo Desktop shipped a newer UI shell without ever blocking launch
  setTimeout(async () => {
    try {
      const r = await fetch('/api/ping', { cache: 'no-store' });
      const j = await r.json();
      if (j && j.uiVersion && String(j.uiVersion) !== '5' && 'caches' in window) {
        const c = await caches.open('velo-flow-shell-v5');
        const fresh = await fetch('/', { cache: 'reload' });
        if (fresh && fresh.ok) await c.put('/', fresh);
      }
    } catch (_) {}
  }, 2800);
}

async function loadItems() {
  if (!token) return false;
  try {
    const ctrl = typeof AbortController !== 'undefined' ? new AbortController() : null;
    const t = ctrl ? setTimeout(() => ctrl.abort(), 5000) : null;
    const res = await fetch('/api/items', {
      headers: { Authorization: 'Bearer ' + token },
      signal: ctrl ? ctrl.signal : undefined
    });
    if (t) clearTimeout(t);
    if (res.status === 401) {
      localStorage.removeItem(TOKEN_KEY);
      token = '';
      enterPair();
      return false;
    }
    if (!res.ok) return false;
    items = await res.json();
    saveItemsCache();
    renderItems(false);
    showBanner('');
    return true;
  } catch (_) {
    return false;
  }
}

function reconnectNow() {
  if (!token) return;
  reconnectAttempts = 0;
  clearTimeout(reconnectTimer);
  clearTimeout(fallbackTimer);
  gotSnapshot = false;
  $('wsDot').classList.remove('live', 'err');
  $('wsLabel').textContent = 'Connecting...';
  connectWs();
  fallbackTimer = setTimeout(() => { if (!gotSnapshot && token) loadItems(); }, 1000);
}

function connectWs() {
  if (!token) return;
  if (ws) {
    try { ws.onopen = ws.onclose = ws.onerror = ws.onmessage = null; ws.close(); } catch (_) {}
    ws = null;
  }
  const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
  let sock;
  try {
    sock = new WebSocket(`${proto}//${location.host}/ws?token=${encodeURIComponent(token)}`);
  } catch (_) {
    scheduleReconnect();
    return;
  }
  ws = sock;
  sock.onopen = () => {
    if (ws !== sock) return;
    reconnectAttempts = 0;
    $('wsDot').classList.remove('err');
    $('wsDot').classList.add('live');
    $('wsLabel').textContent = 'Live';
    showBanner('');
  };
  sock.onerror = () => {
    try { sock.close(); } catch (_) {}
  };
  sock.onclose = () => {
    if (ws !== sock) return;
    $('wsDot').classList.remove('live');
    $('wsDot').classList.add('err');
    $('wsLabel').textContent = 'Offline';
    scheduleReconnect();
  };
  sock.onmessage = (ev) => {
    if (ws !== sock) return;
    try {
      const msg = JSON.parse(ev.data);
      if (msg.event === 'snapshot') {
        gotSnapshot = true;
        clearTimeout(fallbackTimer);
        items = msg.items || [];
        saveItemsCache();
        renderItems(true);
      } else if (msg.event === 'itemAdded') {
        items = [msg.item, ...items.filter(i => i.id !== msg.item.id && !String(i.id).startsWith('tmp_'))];
        saveItemsCache();
        renderItems(true);
      } else if (msg.event === 'itemDeleted') {
        items = items.filter(i => i.id !== msg.id);
        saveItemsCache();
        renderItems(false);
      } else if (msg.event === 'itemPinned') {
        items = items.map(i => i.id === msg.id ? { ...i, pinned: msg.pinned } : i);
        saveItemsCache();
        renderItems(false);
      } else if (msg.event === 'cleared') {
        items = [];
        saveItemsCache();
        renderItems(false);
      }
    } catch (_) {}
  };
}

function scheduleReconnect() {
  if (!token) return;
  reconnectAttempts++;
  if (reconnectAttempts >= 2) {
    showBanner('Velo Desktop unreachable. Make sure Velo is open on PC (or re-scan QR if HTTPS tunnel restarted).');
  }
  const delay = Math.min(8000, 1400 * reconnectAttempts);
  clearTimeout(reconnectTimer);
  reconnectTimer = setTimeout(() => {
    if (document.visibilityState !== 'hidden' && token) {
      connectWs();
      loadItems();
    }
  }, delay);
}

// Auto-reconnect immediately whenever iOS Home Screen PWA returns from background!
function handleResume() {
  resetViewportSnap();
  if (!token) return;
  if (!ws || ws.readyState !== WebSocket.OPEN) {
    reconnectNow();
  } else {
    loadItems();
  }
}
document.addEventListener('visibilitychange', () => {
  if (document.visibilityState === 'visible') handleResume();
});
window.addEventListener('pageshow', (e) => {
  if (e.persisted) handleResume();
});
window.addEventListener('online', handleResume);

function esc(s) {
  return String(s || '').replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;').replace(/"/g,'&quot;').replace(/'/g,'&#39;');
}
function fmtSize(b) {
  if (!b) return '';
  if (b < 1024) return b + ' B';
  if (b < 1048576) return (b/1024).toFixed(1) + ' KB';
  return (b/1048576).toFixed(1) + ' MB';
}
function isFromMe(senderName) {
  const s = String(senderName || '').trim().toLowerCase();
  const me = String(myDeviceName || '').trim().toLowerCase();
  if (!s) return false;
  if (me && s === me) return true;
  if (/iphone|ipad|ios/.test(s) && /iPhone|iPad/.test(navigator.userAgent)) return true;
  return false;
}

let imgHydrateTimer = null;
function hydrateChatImages() {
  document.querySelectorAll('img[data-lazy-src]').forEach((im) => {
    const u = im.getAttribute('data-lazy-src');
    if (u) {
      im.removeAttribute('data-lazy-src');
      im.src = u;
    }
  });
}

function renderItems(scrollDown = false, deferImages = false) {
  const el = $('itemsList');
  if (!items.length) {
    el.innerHTML = '<div class="empty">No messages yet.<br/>Send a message, link, or photo below to chat with your PC.</div>';
    return;
  }
  const ordered = [...items].sort((a, b) => (a.createdAt || 0) - (b.createdAt || 0));
  el.innerHTML = ordered.map(it => {
    const mine = isFromMe(it.senderName);
    const isPending = String(it.id || '').startsWith('tmp_');
    const fileUrl = it._localPreviewUrl || `/api/files/${encodeURIComponent(it.id)}?token=${encodeURIComponent(token)}`;
    const timeStr = isPending
      ? (it._statusText || 'Sending...')
      : new Date((it.createdAt || 0) * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
    const pinBadge = it.pinned ? '<span class="chat-pin-tag">Pinned</span>' : '';

    let bubbleClass = 'chat-bubble';
    let body = '';
    if (it.kind === 'link' && /^https?:\/\//i.test(it.content || '')) {
      body = `<a href="${esc(it.content)}" target="_blank" rel="noopener noreferrer">${esc(it.title || it.content)}</a><div class="chat-link-sub">${esc(it.content)}</div>`;
    } else if (it.kind === 'image') {
      bubbleClass += ' img-bubble';
      const imgAttr = deferImages && !it._localPreviewUrl
        ? `data-lazy-src="${fileUrl}"`
        : `src="${fileUrl}"`;
      body = `<a href="${fileUrl}" target="_blank" rel="noopener noreferrer"><img ${imgAttr} loading="lazy" decoding="async" alt="${esc(it.fileName || 'Photo')}" /></a>`;
    } else if (it.kind === 'file') {
      body = `<div class="chat-file-row"><div><a href="${fileUrl}" download="${esc(it.fileName || 'file')}">${esc(it.fileName || it.content)}</a><div class="chat-file-meta">${fmtSize(it.fileSize)}</div></div></div>`;
    } else {
      body = `<div class="chat-text">${esc(it.content)}</div>`;
    }

    const showAct = activeActionRowId === it.id ? ' show-actions' : '';
    return `<div class="chat-row ${mine ? 'mine' : ''}${isPending ? ' pending' : ''}${showAct}" data-row-id="${esc(it.id)}">${!mine ? `<div class="chat-sender">${esc(it.senderName)}</div>` : ''}<div class="${bubbleClass}">${body}<div class="chat-time">${pinBadge}<span>${esc(timeStr)}</span></div></div>${!isPending ? `<div class="chat-actions">${it.kind === 'note' || it.kind === 'link' ? `<button class="ghost" data-act="copy" data-id="${esc(it.id)}">Copy</button>` : ''}${it.kind === 'file' || it.kind === 'image' ? `<a href="${fileUrl}" download="${esc(it.fileName || 'file')}"><button class="ghost" type="button">Save</button></a>` : ''}<button class="ghost" data-act="pin" data-id="${esc(it.id)}">${it.pinned ? 'Unpin' : 'Pin'}</button><button class="danger" data-act="del" data-id="${esc(it.id)}">Delete</button></div>` : ''}</div>`;
  }).join('');

  if (scrollDown) scrollFeedToBottom(false);
  if (deferImages) {
    clearTimeout(imgHydrateTimer);
    imgHydrateTimer = setTimeout(hydrateChatImages, 90);
  }
}

$('itemsList').addEventListener('click', (e) => {
  const btn = e.target && e.target.closest ? e.target.closest('button[data-act]') : null;
  if (btn) {
    const act = btn.dataset.act;
    const id = btn.dataset.id;
    if (!id) return;
    if (act === 'copy') copyItem(id, btn);
    else if (act === 'pin') pinItem(id);
    else if (act === 'del') delItem(id);
    return;
  }
  if (e.target.closest('a')) return;
  const row = e.target.closest('.chat-row');
  if (row) {
    const id = row.dataset.rowId;
    activeActionRowId = activeActionRowId === id ? null : id;
    $('itemsList').querySelectorAll('.chat-row').forEach((r) => {
      r.classList.toggle('show-actions', r.dataset.rowId === activeActionRowId);
    });
  }
});

async function copyItem(id, btn) {
  const it = items.find(x => x.id === id);
  if (!it) return;
  const txt = it.content || '';
  try {
    if (navigator.clipboard && window.isSecureContext) await navigator.clipboard.writeText(txt);
    else {
      const ta = document.createElement('textarea');
      ta.value = txt; ta.style.position = 'fixed'; ta.style.opacity = '0';
      document.body.appendChild(ta); ta.focus(); ta.select(); document.execCommand('copy'); ta.remove();
    }
    if (btn) { const prev = btn.textContent; btn.textContent = 'Copied'; setTimeout(() => btn.textContent = prev, 1200); }
  } catch (_) {}
}
async function pinItem(id) {
  try {
    await fetch(`/api/items/${encodeURIComponent(id)}/pin`, { method: 'POST', headers: { Authorization: 'Bearer ' + token } });
  } catch (_) {
    showBanner('Could not reach Velo Desktop to pin message.');
  }
}
async function delItem(id) {
  try {
    const res = await fetch(`/api/items/${encodeURIComponent(id)}`, { method: 'DELETE', headers: { Authorization: 'Bearer ' + token } });
    if (res.ok) {
      items = items.filter(i => i.id !== id);
      saveItemsCache();
      renderItems(false);
    }
  } catch (_) {
    showBanner('Could not reach Velo Desktop to delete message.');
  }
}

async function sendText() {
  const input = $('msgInput');
  const val = input.value.trim();
  if (!val || !token) return;
  input.value = '';
  input.style.height = 'auto';

  const tmpId = 'tmp_' + Date.now();
  const optimistic = {
    id: tmpId,
    kind: /^https?:\/\//i.test(val) ? 'link' : 'note',
    content: val,
    senderName: myDeviceName,
    pinned: false,
    createdAt: Math.floor(Date.now() / 1000),
    _statusText: 'Sending...'
  };
  items = [optimistic, ...items];
  renderItems(true);

  try {
    const res = await fetch('/api/items', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Authorization: 'Bearer ' + token },
      body: JSON.stringify({ content: val })
    });
    if (res.status === 401) {
      localStorage.removeItem(TOKEN_KEY);
      token = '';
      enterPair();
      return;
    }
    if (!res.ok) {
      const errTxt = await res.text().catch(() => '');
      items = items.filter(i => i.id !== tmpId);
      input.value = val;
      renderItems(false);
      showBanner(`Send failed (${res.status}): ${errTxt || 'Check Velo Desktop connection'}`);
      return;
    }
    const created = await res.json();
    items = [created, ...items.filter(i => i.id !== tmpId && i.id !== created.id)];
    saveItemsCache();
    renderItems(true);
    showBanner('');
    if (!ws || ws.readyState !== WebSocket.OPEN) connectWs();
  } catch (_) {
    items = items.filter(i => i.id !== tmpId);
    input.value = val;
    renderItems(false);
    showBanner('Failed to send — Velo Desktop is unreachable. Tap Retry.');
  }
}

$('sendBtn').onclick = sendText;
$('statusPill').onclick = reconnectNow;
$('connRetryBtn').onclick = reconnectNow;

$('msgInput').addEventListener('input', () => {
  const ta = $('msgInput');
  ta.style.height = 'auto';
  ta.style.height = Math.min(ta.scrollHeight, 116) + 'px';
});
$('msgInput').addEventListener('blur', () => {
  setTimeout(resetViewportSnap, 60);
  setTimeout(resetViewportSnap, 260);
});
$('msgInput').addEventListener('keydown', (e) => {
  if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); sendText(); }
});

// Native direct-tap <input type="file"> inside #attachBtn opens iOS Photo Library reliably even when keyboard is open!
$('fileInput').addEventListener('click', () => {
  if (document.activeElement === $('msgInput')) {
    $('msgInput').blur();
  }
});

window.addEventListener('focus', () => {
  setTimeout(resetViewportSnap, 80);
  setTimeout(resetViewportSnap, 300);
});

$('fileInput').onchange = async (e) => {
  setTimeout(resetViewportSnap, 60);
  setTimeout(resetViewportSnap, 280);
  const fileList = Array.from(e.target.files || []);
  e.target.value = '';
  if (!fileList.length || !token) return;

  const tmpId = 'tmp_up_' + Date.now();
  const first = fileList[0];
  const isImg = /^image\//i.test(first.type || '') || /\.(png|jpe?g|gif|webp|heic|heif|avif)$/i.test(first.name || '');
  const previewUrl = isImg && typeof URL !== 'undefined' && URL.createObjectURL ? URL.createObjectURL(first) : '';
  items = [{
    id: tmpId,
    kind: isImg ? 'image' : 'file',
    content: first.name || 'Upload',
    fileName: first.name || 'Upload',
    fileSize: first.size || 0,
    senderName: myDeviceName,
    pinned: false,
    createdAt: Math.floor(Date.now() / 1000),
    _localPreviewUrl: previewUrl,
    _statusText: fileList.length > 1 ? `Uploading ${fileList.length} files...` : 'Uploading...'
  }, ...items];
  renderItems(true);

  try {
    const fd = new FormData();
    for (const f of fileList) {
      fd.append('file', f, f.name || 'photo.jpg');
    }
    const res = await fetch('/api/upload', {
      method: 'POST',
      headers: { Authorization: 'Bearer ' + token },
      body: fd
    });
    if (previewUrl) { try { URL.revokeObjectURL(previewUrl); } catch (_) {} }
    if (res.status === 401) {
      localStorage.removeItem(TOKEN_KEY);
      token = '';
      enterPair();
      return;
    }
    if (!res.ok) {
      const errTxt = await res.text().catch(() => '');
      items = items.filter(i => i.id !== tmpId);
      renderItems(false);
      showBanner(`Upload failed (${res.status}): ${errTxt || 'Check file size or connection'}`);
      return;
    }
    const createdArr = await res.json().catch(() => []);
    const createdIds = new Set((createdArr || []).map(c => c.id));
    items = [...(createdArr || []), ...items.filter(i => i.id !== tmpId && !createdIds.has(i.id))];
    saveItemsCache();
    renderItems(true);
    showBanner('');
    if (!ws || ws.readyState !== WebSocket.OPEN) connectWs();
  } catch (err) {
    if (previewUrl) { try { URL.revokeObjectURL(previewUrl); } catch (_) {} }
    items = items.filter(i => i.id !== tmpId);
    renderItems(false);
    showBanner('Upload failed — Velo Desktop unreachable. Tap Retry.');
  }
};

$('pairSubmit').onclick = () => pair($('codeInput').value, $('deviceInput').value);
$('iosHelpBtn').onclick = () => $('iosShareCard').classList.toggle('hidden');
$('iosShareClose').onclick = () => $('iosShareCard').classList.add('hidden');
$('iosPwaHintBtn').onclick = () => $('iosPwaHint').classList.toggle('hidden');
$('copyShareUrlBtn').onclick = async () => {
  const txt = $('iosShareUrl').textContent || '';
  try {
    if (navigator.clipboard && window.isSecureContext) await navigator.clipboard.writeText(txt);
    else {
      const ta = document.createElement('textarea');
      ta.value = txt; ta.style.position = 'fixed'; ta.style.opacity = '0';
      document.body.appendChild(ta); ta.focus(); ta.select(); document.execCommand('copy'); ta.remove();
    }
    const b = $('copyShareUrlBtn');
    const prev = b.textContent; b.textContent = 'Copied'; setTimeout(() => b.textContent = prev, 1400);
  } catch (_) {}
};
$('unpairBtn').onclick = () => {
  localStorage.removeItem(TOKEN_KEY);
  token = '';
  if (ws) { try { ws.close(); } catch (_) {} ws = null; }
  enterPair();
};

(async () => {
  const params = new URLSearchParams(location.search);
  const autoTok = params.get('autologin');
  if (autoTok && autoTok.startsWith('vflow_')) {
    token = autoTok;
    try { localStorage.setItem(TOKEN_KEY, token); } catch (_) {}
    history.replaceState(null, '', '/');
  }
  const autoCode = params.get('pair');
  if (token) {
    if (autoCode) history.replaceState(null, '', '/');
    enterFeed();
    return;
  }
  if (autoCode) {
    $('codeInput').value = autoCode;
    const ok = await pair(autoCode, defaultDeviceName());
    if (ok) return;
  }
  enterPair();
})();
</script>
</body>
</html>
"##;

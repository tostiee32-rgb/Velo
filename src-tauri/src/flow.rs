use crate::models::{BrowserSettings, FlowDevicePublic, FlowItem, FlowStatus};
use crate::storage::Storage;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};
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

        let mime = mime_guess::from_path(&safe_name)
            .first_or_octet_stream()
            .to_string();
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
}

impl FlowManager {
    pub fn new(storage: Arc<Storage>, settings: &BrowserSettings) -> Self {
        Self {
            state: FlowServerState::new(storage, settings),
            shutdown_tx: Mutex::new(None),
            running: AtomicBool::new(false),
            active_port: RwLock::new(settings.flow_port),
            bind_ip_pref: RwLock::new(settings.flow_bind_ip.clone()),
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

    pub async fn stop(&self) {
        let mut guard = self.shutdown_tx.lock().await;
        if let Some(tx) = guard.take() {
            let _ = tx.send(());
        }
        self.running.store(false, Ordering::SeqCst);
    }

    pub fn status(&self) -> FlowStatus {
        let ips = discover_lan_ipv4s();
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
        let port = self.active_port.read().map(|p| *p).unwrap_or(47832);
        let pair_code = self.state.current_pair_code();
        let pair_url = format!("http://{}:{}/?pair={}", selected_ip, port, pair_code);
        let qr_svg = render_qr_svg(&pair_url);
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
            pair_url,
            pair_code,
            qr_svg,
            connected_clients: self.state.connected_clients.load(Ordering::Relaxed),
            devices,
        }
    }
}

pub fn build_router(state: Arc<FlowServerState>) -> Router {
    Router::new()
        .route("/", get(serve_mobile_pwa))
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
    Json(serde_json::json!({ "ok": true, "service": "velo-flow", "version": "1.0.0" }))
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
        Ok(dev) => (
            StatusCode::OK,
            Json(PairResponse {
                token: dev.token,
                device_id: dev.id,
                device_name: dev.name,
            }),
        )
            .into_response(),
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
    match state.storage.get_flow_items(200) {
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

    let mut created_items = Vec::new();
    while let Ok(Some(field)) = multipart.next_field().await {
        let filename = field
            .file_name()
            .map(|s| s.to_string())
            .unwrap_or_else(|| "upload.bin".into());
        match field.bytes().await {
            Ok(bytes) => {
                if bytes.is_empty() {
                    continue;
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
        "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/webp" | "image/avif"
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
    ws.on_upgrade(move |socket| handle_ws(socket, state))
}

async fn handle_ws(socket: WebSocket, state: Arc<FlowServerState>) {
    state.connected_clients.fetch_add(1, Ordering::Relaxed);
    let mut rx = state.tx.subscribe();
    let (mut sender, mut receiver) = socket.split();

    if let Ok(items) = state.storage.get_flow_items(200) {
        if let Ok(text) = serde_json::to_string(&FlowWsMessage::Snapshot { items }) {
            let _ = sender.send(Message::Text(text)).await;
        }
    }

    let mut send_task = tokio::spawn(async move {
        while let Ok(msg) = rx.recv().await {
            if let Ok(text) = serde_json::to_string(&msg) {
                if sender.send(Message::Text(text)).await.is_err() {
                    break;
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

pub fn discover_lan_ipv4s() -> Vec<String> {
    let mut ips = Vec::new();
    if let Ok(ifaces) = local_ip_address::list_afinet_netifas() {
        for (_name, ip) in ifaces {
            if let std::net::IpAddr::V4(v4) = ip {
                if !v4.is_loopback() && !v4.is_link_local() && !v4.is_unspecified() {
                    let s = v4.to_string();
                    if !ips.contains(&s) {
                        ips.push(s);
                    }
                }
            }
        }
    }
    ips.sort_by_key(|ip| {
        if ip.starts_with("192.168.") {
            0
        } else if ip.starts_with("10.") {
            1
        } else if ip.starts_with("172.") {
            2
        } else {
            3
        }
    });
    if ips.is_empty() {
        if let Ok(ip) = local_ip_address::local_ip() {
            ips.push(ip.to_string());
        } else {
            ips.push("127.0.0.1".into());
        }
    }
    ips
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

const PWA_MANIFEST_JSON: &str = r##"{
  "name": "Velo Flow",
  "short_name": "Velo Flow",
  "description": "Cross-device sync companion for Velo Browser",
  "start_url": "/",
  "scope": "/",
  "display": "standalone",
  "background_color": "#0e1117",
  "theme_color": "#0e1117",
  "icons": [
    {
      "src": "/icon-256.png",
      "sizes": "512x512",
      "type": "image/png",
      "purpose": "any maskable"
    }
  ]
}"##;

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

async fn serve_pwa_manifest() -> Response {
    (
        [
            (header::CONTENT_TYPE, "application/manifest+json; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        PWA_MANIFEST_JSON,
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

async fn serve_mobile_pwa() -> Html<&'static str> {
    Html(MOBILE_FLOW_PWA_HTML)
}

const MOBILE_FLOW_PWA_HTML: &str = r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8" />
<meta name="viewport" content="width=device-width, initial-scale=1, maximum-scale=1, viewport-fit=cover" />
<meta name="apple-mobile-web-app-capable" content="yes" />
<meta name="apple-mobile-web-app-status-bar-style" content="black-translucent" />
<meta name="apple-mobile-web-app-title" content="Velo Flow" />
<meta name="theme-color" content="#0e1117" />
<link rel="manifest" href="/manifest.webmanifest" />
<link rel="apple-touch-icon" href="/apple-touch-icon.png" />
<link rel="icon" type="image/png" href="/icon-256.png" />
<title>Velo Flow</title>
<style>
  :root {
    --bg: #0e1117; --surface: #161b24; --surface2: #1e2532;
    --border: rgba(255,255,255,0.09); --text: #eef2f8; --muted: #93a0b4;
    --accent: #4f8cff; --danger: #ff5c6c; --success: #2dd4bf;
  }
  * { box-sizing: border-box; }
  body {
    margin: 0; font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
    background: var(--bg); color: var(--text); min-height: 100dvh; display: flex; flex-direction: column;
  }
  header {
    padding: calc(12px + env(safe-area-inset-top)) 16px 12px; background: var(--surface); border-bottom: 1px solid var(--border);
    display: flex; align-items: center; justify-content: space-between; position: sticky; top: 0; z-index: 10;
  }
  .hdr-actions { display: flex; gap: 6px; align-items: center; }
  .share-guide { font-size: 13px; line-height: 1.5; color: var(--muted); }
  .share-guide ol { margin: 8px 0 10px 18px; padding: 0; }
  .share-guide code { background: var(--surface2); color: var(--text); padding: 2px 5px; border-radius: 5px; font-size: 12px; word-break: break-all; }
  .brand { display: flex; align-items: center; gap: 10px; font-weight: 700; font-size: 17px; }
  .dot { width: 9px; height: 9px; border-radius: 50%; background: var(--muted); }
  .dot.live { background: var(--success); box-shadow: 0 0 8px var(--success); }
  main { flex: 1; padding: 14px; max-width: 680px; width: 100%; margin: 0 auto; display: flex; flex-direction: column; gap: 12px; }
  .card { background: var(--surface); border: 1px solid var(--border); border-radius: 14px; padding: 14px; }
  .pair-box { display: flex; flex-direction: column; gap: 10px; max-width: 400px; margin: 40px auto; }
  input, textarea {
    width: 100%; background: var(--surface2); border: 1px solid var(--border); color: var(--text);
    border-radius: 10px; padding: 11px 12px; font-size: 15px; outline: none; font-family: inherit;
  }
  input:focus, textarea:focus { border-color: var(--accent); }
  button {
    background: var(--accent); color: #fff; border: none; border-radius: 10px;
    padding: 10px 14px; font-size: 14px; font-weight: 600; cursor: pointer;
  }
  button.ghost { background: var(--surface2); color: var(--text); }
  button.danger { background: rgba(255,92,108,0.16); color: var(--danger); }
  .composer {
    position: sticky; bottom: 0; background: var(--surface); border-top: 1px solid var(--border);
    padding: 10px 12px calc(10px + env(safe-area-inset-bottom));
  }
  .composer-inner { max-width: 680px; margin: 0 auto; display: flex; gap: 8px; align-items: flex-end; }
  .composer textarea { min-height: 44px; max-height: 120px; resize: none; }
  .item { display: flex; flex-direction: column; gap: 6px; }
  .item-meta { display: flex; justify-content: space-between; align-items: center; font-size: 12px; color: var(--muted); }
  .item-body { font-size: 15px; line-height: 1.45; word-break: break-word; white-space: pre-wrap; }
  .item-body a { color: #7bb0ff; text-decoration: none; }
  .item-body img { max-width: 100%; max-height: 280px; border-radius: 10px; margin-top: 4px; display: block; }
  .item-actions { display: flex; gap: 6px; flex-wrap: wrap; margin-top: 2px; }
  .item-actions button { padding: 6px 10px; font-size: 12px; border-radius: 8px; }
  .empty { text-align: center; color: var(--muted); padding: 48px 16px; }
  .hidden { display: none !important; }
  .badge { font-size: 11px; padding: 2px 7px; border-radius: 99px; background: rgba(79,140,255,0.18); color: #8cb7ff; }
</style>
</head>
<body>
<header>
  <div class="brand">
    <svg viewBox="0 0 28 28" width="24" height="24" fill="none" style="flex-shrink:0">
      <defs>
        <linearGradient id="mfGrad" x1="2" y1="2" x2="26" y2="26" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stop-color="#1b3f94"/>
          <stop offset="55%" stop-color="#06b6d4"/>
          <stop offset="100%" stop-color="#2dd4bf"/>
        </linearGradient>
      </defs>
      <rect width="28" height="28" rx="7" fill="url(#mfGrad)"/>
      <path d="M6.8 15.6C9.2 8.8 15.2 7.8 20.4 11.4M20.4 11.4L17 11.2M20.4 11.4L19.6 8.2" stroke="#fff" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/>
      <path d="M21.2 12.4C18.8 19.2 12.8 20.2 7.6 16.6M7.6 16.6L11 16.8M7.6 16.6L8.4 19.8" stroke="#a5f3fc" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/>
      <circle cx="14" cy="14" r="1.4" fill="#fff"/>
    </svg>
    <span>Velo Flow</span>
    <span class="dot" id="wsDot"></span>
  </div>
  <div class="hdr-actions">
    <button class="ghost hidden" id="iosHelpBtn" style="padding:6px 10px;font-size:12px">iOS Share</button>
    <button class="ghost" id="unpairBtn" style="padding:6px 10px;font-size:12px">Unpair</button>
  </div>
</header>

<main id="pairScreen" class="hidden">
  <div class="card pair-box">
    <h2 style="margin:0">Connect to Velo Desktop</h2>
    <p style="margin:0;color:var(--muted);font-size:14px">Enter the 6-digit pairing code shown in your Velo browser Flow panel, or scan the QR code.</p>
    <input id="codeInput" placeholder="6-digit code" inputmode="numeric" maxlength="6" />
    <input id="deviceInput" placeholder="Device name (e.g. iPhone, Chromebook)" />
    <button id="pairSubmit">Pair Device</button>
    <div id="pairErr" style="color:var(--danger);font-size:13px"></div>
  </div>
</main>

<main id="feedScreen" class="hidden">
  <div id="iosShareCard" class="card share-guide hidden">
    <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:6px">
      <strong style="color:var(--text);font-size:14px">Add "Send to Velo Flow" to iOS Share Sheet</strong>
      <button class="ghost" id="iosShareClose" style="padding:3px 8px;font-size:12px">&times;</button>
    </div>
    <div>Send links or text straight from Safari, YouTube, or Notes in 1 tap:</div>
    <ol>
      <li>Open Apple's built-in <strong>Shortcuts</strong> app and tap <strong>+</strong>.</li>
      <li>Tap the title &rarr; enable <strong>Show in Share Sheet</strong> (accepts URLs &amp; Text).</li>
      <li>Add action <strong>Get Contents of URL</strong>, paste the Share URL below, set Method to <strong>POST</strong>, Request Body to <strong>File</strong>, and pick <strong>Shortcut Input</strong>.</li>
      <li>Name it <strong>Send to Velo Flow</strong> and tap Done!</li>
    </ol>
    <div style="margin-bottom:8px"><code id="iosShareUrl"></code></div>
    <div style="display:flex;gap:8px;flex-wrap:wrap">
      <button id="copyShareUrlBtn" style="padding:7px 12px;font-size:12.5px">Copy Share URL</button>
      <button class="ghost" id="iosPwaHintBtn" style="padding:7px 12px;font-size:12.5px">Home Screen App Tip</button>
    </div>
    <div id="iosPwaHint" class="hidden" style="margin-top:8px;font-size:12px">
      In Safari, tap the <strong>Share</strong> icon &rarr; <strong>Add to Home Screen</strong> to install Velo Flow with its native icon and full-screen mode.
    </div>
  </div>
  <div id="itemsList"></div>
</main>

<div id="composerBar" class="composer hidden">
  <div class="composer-inner">
    <input type="file" id="fileInput" multiple class="hidden" />
    <button class="ghost" id="attachBtn" title="Send file or photo">+</button>
    <textarea id="msgInput" rows="1" placeholder="Send note or link to Velo..."></textarea>
    <button id="sendBtn">Send</button>
  </div>
</div>

<script>
const TOKEN_KEY = 'velo_flow_token';
let token = localStorage.getItem(TOKEN_KEY) || '';
let items = [];
let ws = null;
const $ = (id) => document.getElementById(id);

function defaultDeviceName() {
  const ua = navigator.userAgent;
  if (/iPhone/.test(ua)) return 'iPhone';
  if (/iPad/.test(ua)) return 'iPad';
  if (/Android/.test(ua)) return 'Android';
  if (/CrOS/.test(ua)) return 'ChromeOS';
  return 'Web Companion';
}
$('deviceInput').value = defaultDeviceName();

async function pair(code, deviceName) {
  $('pairErr').textContent = '';
  const res = await fetch('/api/pair', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ code: String(code).trim(), device_name: deviceName || defaultDeviceName() })
  });
  if (!res.ok) {
    const j = await res.json().catch(() => ({}));
    $('pairErr').textContent = j.error || 'Pairing failed';
    return false;
  }
  const data = await res.json();
  token = data.token;
  localStorage.setItem(TOKEN_KEY, token);
  history.replaceState(null, '', '/');
  enterFeed();
  return true;
}

function enterPair() {
  $('pairScreen').classList.remove('hidden');
  $('feedScreen').classList.add('hidden');
  $('composerBar').classList.add('hidden');
  $('unpairBtn').classList.add('hidden');
  $('iosHelpBtn').classList.add('hidden');
  $('iosShareCard').classList.add('hidden');
  $('wsDot').classList.remove('live');
}

function enterFeed() {
  $('pairScreen').classList.add('hidden');
  $('feedScreen').classList.remove('hidden');
  $('composerBar').classList.remove('hidden');
  $('unpairBtn').classList.remove('hidden');
  $('iosHelpBtn').classList.remove('hidden');
  $('iosShareUrl').textContent = `${location.origin}/api/share?token=${encodeURIComponent(token)}`;
  loadItems();
  connectWs();
}

async function loadItems() {
  const res = await fetch('/api/items', { headers: { Authorization: 'Bearer ' + token } });
  if (res.status === 401) {
    localStorage.removeItem(TOKEN_KEY);
    token = '';
    enterPair();
    return;
  }
  items = await res.json();
  renderItems();
}

function connectWs() {
  if (ws) { try { ws.close(); } catch(_){} }
  const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
  ws = new WebSocket(`${proto}//${location.host}/ws?token=${encodeURIComponent(token)}`);
  ws.onopen = () => $('wsDot').classList.add('live');
  ws.onclose = () => {
    $('wsDot').classList.remove('live');
    if (token) setTimeout(connectWs, 2500);
  };
  ws.onmessage = (e) => {
    try {
      const msg = JSON.parse(e.data);
      if (msg.event === 'snapshot') { items = msg.items; renderItems(); }
      else if (msg.event === 'itemAdded') {
        items = [msg.item, ...items.filter(i => i.id !== msg.item.id)];
        renderItems();
      } else if (msg.event === 'itemDeleted') {
        items = items.filter(i => i.id !== msg.id);
        renderItems();
      } else if (msg.event === 'itemPinned') {
        items = items.map(i => i.id === msg.id ? { ...i, pinned: msg.pinned } : i);
        items.sort((a, b) => (b.pinned - a.pinned) || (b.createdAt - a.createdAt));
        renderItems();
      } else if (msg.event === 'cleared') {
        items = [];
        renderItems();
      }
    } catch (_) {}
  };
}

function esc(s) {
  return String(s || '').replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;').replace(/"/g,'&quot;');
}
function fmtSize(b) {
  if (!b) return '';
  if (b < 1024) return b + ' B';
  if (b < 1048576) return (b/1024).toFixed(1) + ' KB';
  return (b/1048576).toFixed(1) + ' MB';
}

function renderItems() {
  const el = $('itemsList');
  if (!items.length) {
    el.innerHTML = '<div class="empty">Your Velo Flow is empty.<br/>Send a note, link, photo, or file below!</div>';
    return;
  }
  el.innerHTML = items.map(it => {
    const fileUrl = `/api/files/${encodeURIComponent(it.id)}?token=${encodeURIComponent(token)}`;
    let body = '';
    if (it.kind === 'link' && /^https?:\/\//i.test(it.content || '')) {
      body = `<a href="${esc(it.content)}" target="_blank" rel="noopener noreferrer">${esc(it.title || it.content)}</a><div style="font-size:12px;color:var(--muted);margin-top:2px">${esc(it.content)}</div>`;
    } else if (it.kind === 'image') {
      body = `<div>${esc(it.fileName || it.content)} <span class="badge">${fmtSize(it.fileSize)}</span></div><a href="${fileUrl}" target="_blank"><img src="${fileUrl}" alt="" /></a>`;
    } else if (it.kind === 'file') {
      body = `<a href="${fileUrl}" download="${esc(it.fileName || 'file')}">${esc(it.fileName || it.content)}</a> <span class="badge">${fmtSize(it.fileSize)}</span>`;
    } else {
      body = esc(it.content);
    }
    const timeStr = new Date(it.createdAt * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
    return `
      <div class="card item" style="margin-bottom:10px">
        <div class="item-meta">
          <span>${esc(it.senderName)} ${it.pinned ? '<span class="badge">Pinned</span>' : ''}</span>
          <span>${timeStr}</span>
        </div>
        <div class="item-body">${body}</div>
        <div class="item-actions">
          ${it.kind === 'note' || it.kind === 'link' ? `<button class="ghost" onclick="copyItem('${esc(it.id)}', this)">Copy</button>` : ''}
          ${it.kind === 'file' || it.kind === 'image' ? `<a href="${fileUrl}" download="${esc(it.fileName || 'file')}"><button class="ghost">Download</button></a>` : ''}
          <button class="ghost" onclick="pinItem('${esc(it.id)}')">${it.pinned ? 'Unpin' : 'Pin'}</button>
          <button class="danger" onclick="delItem('${esc(it.id)}')">Delete</button>
        </div>
      </div>`;
  }).join('');
}

window.copyItem = async (id, btn) => {
  const it = items.find(x => x.id === id);
  if (!it) return;
  const txt = it.content || '';
  try {
    if (navigator.clipboard && window.isSecureContext) {
      await navigator.clipboard.writeText(txt);
    } else {
      const ta = document.createElement('textarea');
      ta.value = txt;
      ta.style.position = 'fixed';
      ta.style.opacity = '0';
      document.body.appendChild(ta);
      ta.focus();
      ta.select();
      document.execCommand('copy');
      ta.remove();
    }
    if (btn) { const prev = btn.textContent; btn.textContent = 'Copied!'; setTimeout(() => btn.textContent = prev, 1200); }
  } catch (_) {}
};
window.pinItem = async (id) => {
  await fetch(`/api/items/${encodeURIComponent(id)}/pin`, { method: 'POST', headers: { Authorization: 'Bearer ' + token } });
};
window.delItem = async (id) => {
  await fetch(`/api/items/${encodeURIComponent(id)}`, { method: 'DELETE', headers: { Authorization: 'Bearer ' + token } });
};

async function sendText() {
  const val = $('msgInput').value.trim();
  if (!val) return;
  $('msgInput').value = '';
  await fetch('/api/items', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', Authorization: 'Bearer ' + token },
    body: JSON.stringify({ content: val })
  });
}

$('sendBtn').onclick = sendText;
$('msgInput').addEventListener('keydown', (e) => {
  if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); sendText(); }
});
$('attachBtn').onclick = () => $('fileInput').click();
$('fileInput').onchange = async (e) => {
  const files = e.target.files;
  if (!files || !files.length) return;
  const fd = new FormData();
  for (const f of files) fd.append('file', f);
  await fetch('/api/upload', { method: 'POST', headers: { Authorization: 'Bearer ' + token }, body: fd });
  e.target.value = '';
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
    const prev = b.textContent; b.textContent = 'Copied!'; setTimeout(() => b.textContent = prev, 1400);
  } catch (_) {}
};
$('unpairBtn').onclick = () => {
  localStorage.removeItem(TOKEN_KEY);
  token = '';
  if (ws) ws.close();
  enterPair();
};

(async () => {
  const params = new URLSearchParams(location.search);
  const autoCode = params.get('pair');
  if (autoCode && !token) {
    $('codeInput').value = autoCode;
    const ok = await pair(autoCode, defaultDeviceName());
    if (ok) return;
  }
  if (token) enterFeed();
  else enterPair();
})();
</script>
</body>
</html>
"##;

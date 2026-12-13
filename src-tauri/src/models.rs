use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchEngine {
    pub id: String,
    pub name: String,
    pub keyword: String,
    pub url_template: String,
    pub suggest_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NtpShortcut {
    pub id: String,
    pub title: String,
    pub url: String,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct BrowserSettings {
    pub startup_mode: String,
    pub startup_urls: Vec<String>,
    pub homepage_url: String,
    pub show_home_button: bool,
    pub default_search_engine: String,
    pub search_engines: Vec<SearchEngine>,
    pub omnibox_suggestions: bool,

    pub theme: String,
    pub accent_color: String,
    pub tab_layout: String,
    pub show_bookmarks_bar: bool,
    pub compact_mode: bool,
    pub use_system_titlebar: bool,
    pub default_zoom: f64,
    pub ntp_show_clock: bool,
    pub ntp_show_shortcuts: bool,
    pub ntp_show_flow_widget: bool,
    pub ntp_background: String,
    pub ntp_shortcuts: Vec<NtpShortcut>,

    pub shield_enabled: bool,
    pub safe_browsing_enabled: bool,
    pub block_dangerous_downloads: bool,
    pub block_popups: bool,
    pub https_only: bool,
    pub do_not_track: bool,
    pub custom_blocklist: Vec<String>,
    pub user_agent_override: String,

    pub memory_saver_enabled: bool,
    pub memory_saver_minutes: u64,
    pub max_active_webviews: usize,

    pub download_dir: String,
    pub ask_download_location: bool,
    pub auto_open_downloads_panel: bool,

    pub flow_enabled: bool,
    pub flow_port: u16,
    pub flow_bind_ip: String,
    pub flow_max_upload_mb: u64,
    pub flow_auto_open_links: bool,
    pub flow_device_name: String,
    pub flow_remote_relay_url: String,
}

fn build_url(host: &str, path: &str) -> String {
    format!("https://{}{}", host, path)
}

impl Default for BrowserSettings {
    fn default() -> Self {
        let download_dir = dirs::download_dir()
            .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from(".")))
            .to_string_lossy()
            .to_string();

        Self {
            startup_mode: "newtab".into(),
            startup_urls: vec!["velo://newtab".into()],
            homepage_url: "velo://newtab".into(),
            show_home_button: true,
            default_search_engine: "google".into(),
            search_engines: vec![
                SearchEngine {
                    id: "google".into(),
                    name: "Google".into(),
                    keyword: "!g".into(),
                    url_template: build_url("www.google.com", "/search?q={query}"),
                    suggest_url: Some(build_url(
                        "suggestqueries.google.com",
                        "/complete/search?client=chrome&q={query}",
                    )),
                },
                SearchEngine {
                    id: "duckduckgo".into(),
                    name: "DuckDuckGo".into(),
                    keyword: "!ddg".into(),
                    url_template: build_url("duckduckgo.com", "/?q={query}"),
                    suggest_url: Some(build_url("duckduckgo.com", "/ac/?q={query}&type=list")),
                },
                SearchEngine {
                    id: "bing".into(),
                    name: "Bing".into(),
                    keyword: "!b".into(),
                    url_template: build_url("www.bing.com", "/search?q={query}"),
                    suggest_url: None,
                },
                SearchEngine {
                    id: "brave".into(),
                    name: "Brave Search".into(),
                    keyword: "!br".into(),
                    url_template: build_url("search.brave.com", "/search?q={query}"),
                    suggest_url: None,
                },
                SearchEngine {
                    id: "youtube".into(),
                    name: "YouTube".into(),
                    keyword: "!yt".into(),
                    url_template: build_url("www.youtube.com", "/results?search_query={query}"),
                    suggest_url: None,
                },
                SearchEngine {
                    id: "github".into(),
                    name: "GitHub".into(),
                    keyword: "!gh".into(),
                    url_template: build_url("github.com", "/search?q={query}"),
                    suggest_url: None,
                },
                SearchEngine {
                    id: "wikipedia".into(),
                    name: "Wikipedia".into(),
                    keyword: "!w".into(),
                    url_template: build_url(
                        "en.wikipedia.org",
                        "/wiki/Special:Search?search={query}",
                    ),
                    suggest_url: None,
                },
            ],
            omnibox_suggestions: true,

            theme: "dark".into(),
            accent_color: "#4f8cff".into(),
            tab_layout: "top".into(),
            show_bookmarks_bar: true,
            compact_mode: false,
            use_system_titlebar: false,
            default_zoom: 1.0,
            ntp_show_clock: true,
            ntp_show_shortcuts: true,
            ntp_show_flow_widget: true,
            ntp_background: "aurora".into(),
            ntp_shortcuts: vec![
                NtpShortcut {
                    id: "sc-1".into(),
                    title: "Google".into(),
                    url: build_url("www.google.com", ""),
                    color: "#4285f4".into(),
                },
                NtpShortcut {
                    id: "sc-2".into(),
                    title: "YouTube".into(),
                    url: build_url("www.youtube.com", ""),
                    color: "#ff0033".into(),
                },
                NtpShortcut {
                    id: "sc-3".into(),
                    title: "GitHub".into(),
                    url: build_url("github.com", ""),
                    color: "#6e5494".into(),
                },
                NtpShortcut {
                    id: "sc-4".into(),
                    title: "Wikipedia".into(),
                    url: build_url("en.wikipedia.org", ""),
                    color: "#525c6a".into(),
                },
                NtpShortcut {
                    id: "sc-5".into(),
                    title: "Reddit".into(),
                    url: build_url("www.reddit.com", ""),
                    color: "#ff4500".into(),
                },
                NtpShortcut {
                    id: "sc-6".into(),
                    title: "Velo Flow".into(),
                    url: "velo://flow".into(),
                    color: "#00c2ff".into(),
                },
            ],

            shield_enabled: true,
            safe_browsing_enabled: true,
            block_dangerous_downloads: true,
            block_popups: true,
            https_only: false,
            do_not_track: true,
            custom_blocklist: vec![],
            user_agent_override: String::new(),

            memory_saver_enabled: true,
            memory_saver_minutes: 30,
            max_active_webviews: 12,

            download_dir,
            ask_download_location: false,
            auto_open_downloads_panel: true,

            flow_enabled: true,
            flow_port: 47832,
            flow_bind_ip: "auto".into(),
            flow_max_upload_mb: 50,
            flow_auto_open_links: false,
            flow_device_name: default_device_name(),
            flow_remote_relay_url: String::new(),
        }
    }
}

fn default_device_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .map(|h| format!("Velo ({})", h))
        .unwrap_or_else(|_| "Velo Desktop".into())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabGroup {
    pub id: String,
    pub name: String,
    pub color: String,
    pub collapsed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabInfo {
    pub id: String,
    pub title: String,
    pub url: String,
    pub favicon: Option<String>,
    pub is_loading: bool,
    pub is_pinned: bool,
    pub is_muted: bool,
    pub is_incognito: bool,
    pub is_sleeping: bool,
    pub group_id: Option<String>,
    pub zoom: f64,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub blocked_count: u32,
    #[serde(default)]
    pub ext_blocked_count: u32,
    pub last_active_ts: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClosedTab {
    pub title: String,
    pub url: String,
    pub is_pinned: bool,
    pub group_id: Option<String>,
    pub closed_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserStateSnapshot {
    pub tabs: Vec<TabInfo>,
    pub active_tab_id: Option<String>,
    pub groups: Vec<TabGroup>,
    pub closed_tabs_count: usize,
    pub total_blocked: u64,
    #[serde(default)]
    pub ext_total_blocked: u64,
    pub active_webviews_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub visit_count: i64,
    pub last_visited: i64,
    pub favicon: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bookmark {
    pub id: String,
    pub title: String,
    pub url: String,
    pub folder: String,
    pub position: i64,
    pub created_at: i64,
    pub favicon: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadItem {
    pub id: String,
    pub filename: String,
    pub url: String,
    pub path: String,
    pub status: String,
    pub size_bytes: u64,
    pub started_at: i64,
    pub finished_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Userscript {
    pub id: String,
    pub name: String,
    pub description: String,
    pub match_pattern: String,
    pub code: String,
    pub css: String,
    pub enabled: bool,
    pub built_in: bool,
    #[serde(default)]
    pub icon: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowItem {
    pub id: String,
    pub kind: String,
    pub content: String,
    pub title: Option<String>,
    pub file_name: Option<String>,
    pub file_path: Option<String>,
    pub file_size: Option<u64>,
    pub mime_type: Option<String>,
    pub sender_name: String,
    pub pinned: bool,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowDevice {
    pub id: String,
    pub name: String,
    pub token: String,
    pub paired_at: i64,
    pub last_seen: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowDevicePublic {
    pub id: String,
    pub name: String,
    pub paired_at: i64,
    pub last_seen: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowInterface {
    pub name: String,
    pub ip: String,
    pub is_virtual: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowStatus {
    pub running: bool,
    pub port: u16,
    pub selected_ip: String,
    pub available_ips: Vec<String>,
    #[serde(default)]
    pub interfaces: Vec<FlowInterface>,
    #[serde(default)]
    pub firewall_ok: bool,
    pub pair_url: String,
    pub pair_code: String,
    pub qr_svg: String,
    pub connected_clients: usize,
    pub devices: Vec<FlowDevicePublic>,
    #[serde(default)]
    pub vpn_detected: bool,
    #[serde(default)]
    pub tunnel_active: bool,
    #[serde(default)]
    pub tunnel_url: Option<String>,
    #[serde(default)]
    pub cloud_relay_url: String,
    #[serde(default)]
    pub cloud_active: bool,
    #[serde(default)]
    pub cloud_connected: bool,
    #[serde(default)]
    pub cloud_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OmniboxSuggestion {
    pub kind: String,
    pub title: String,
    pub url: String,
    pub subtitle: String,
    pub tab_id: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct LayoutInsets {
    pub top: f64,
    pub left: f64,
    pub right: f64,
    pub bottom: f64,
    pub overlay_active: bool,
    pub panel_top: f64,
    pub gemini_open: bool,
    pub gemini_width: f64,
    pub gemini_header_height: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemStats {
    pub version: String,
    pub platform: String,
    pub engine: String,
    pub active_webviews: usize,
    pub sleeping_tabs: usize,
    pub total_tabs: usize,
    pub total_blocked: u64,
    pub data_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedSession {
    pub tabs: Vec<SavedTab>,
    pub active_index: usize,
    pub groups: Vec<TabGroup>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedTab {
    pub title: String,
    pub url: String,
    pub is_pinned: bool,
    pub group_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedLogin {
    pub id: String,
    pub name: String,
    pub url: String,
    pub username: String,
    pub password: String,
    pub note: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ChromeImportSummary {
    pub bookmarks_imported: usize,
    pub history_imported: usize,
    pub profiles_scanned: usize,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SafeBrowsingStatus {
    pub enabled: bool,
    pub block_dangerous_downloads: bool,
    pub malware_domains: usize,
    pub phishing_domains: usize,
    pub last_updated: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasswordAuditEntry {
    pub id: String,
    pub breach_count: Option<u64>,
    pub reused_count: usize,
    pub weakness: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShieldStatus {
    pub enabled: bool,
    pub domain_rules_count: usize,
    pub last_updated: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChromeExtInstallResult {
    pub name: String,
    pub scripts_installed: usize,
    pub message: String,
    pub used_native_shield: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UblockPopupState {
    pub ext_id: String,
    pub ext_name: String,
    pub enabled: bool,
    pub shield_enabled: bool,
    pub tab_id: Option<String>,
    pub host: String,
    pub is_internal: bool,
    pub filter_mode: u8,
    pub blocked_on_page: u64,
    pub total_blocked: u64,
    pub rules_count: usize,
    pub theme: String,
    pub accent_color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultBrowserStatus {
    pub is_default: bool,
    pub registered: bool,
    pub current_handler: String,
    pub platform: String,
    pub can_auto_open_settings: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleAccountEntry {
    pub email: String,
    pub name: String,
    pub avatar_data_url: String,
    pub last_used: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleAccountsState {
    pub active_email: Option<String>,
    pub accounts: Vec<GoogleAccountEntry>,
}

use crate::shield::normalize_domain;
use std::collections::HashSet;
use std::path::Path;
use url::Url;

#[derive(Debug, Clone)]
pub struct ThreatHit {
    pub kind: String,
    pub reason: String,
    pub url: String,
}

const BUILTIN_TEST_MALWARE_HOSTS: &[&str] = &[
    "malware.testing.google.test",
    "ianfette.org",
];

const BUILTIN_BRAND_TARGETS: &[&str] = &[
    "google",
    "gmail",
    "youtube",
    "apple",
    "icloud",
    "microsoft",
    "outlook",
    "office365",
    "paypal",
    "amazon",
    "github",
    "discord",
    "steam",
    "steamcommunity",
    "binance",
    "coinbase",
    "netflix",
    "instagram",
    "facebook",
    "whatsapp",
    "chase",
    "bankofamerica",
    "wellsfargo",
];

const DANGEROUS_EXPLOIT_SCHEMES: &[&str] = &[
    "ms-msdt",
    "search-ms",
    "vbscript",
    "mhtml",
    "hcp",
    "shell",
    "ms-officecmd",
    "jscript",
];

const DOUBLE_EXT_BAIT: &[&str] = &[
    "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "jpg", "jpeg", "png", "gif", "txt",
    "mp3", "mp4", "zip", "rar",
];

const EXECUTABLE_EXTS: &[&str] = &[
    "exe", "scr", "pif", "bat", "cmd", "com", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta",
    "ps1", "lnk", "msi", "cpl", "reg", "jar",
];

#[derive(Debug, Clone)]
pub struct SafeBrowsingEngine {
    malware_domains: HashSet<String>,
    phishing_domains: HashSet<String>,
    session_bypasses: HashSet<String>,
    pub last_updated: i64,
}

impl SafeBrowsingEngine {
    pub fn new(initial_threats: Vec<(String, String)>, last_updated: i64) -> Self {
        let mut engine = Self {
            malware_domains: HashSet::new(),
            phishing_domains: HashSet::new(),
            session_bypasses: HashSet::new(),
            last_updated,
        };
        engine.load_entries(initial_threats, last_updated);
        engine
    }

    pub fn load_entries(&mut self, entries: Vec<(String, String)>, last_updated: i64) {
        self.malware_domains.clear();
        self.phishing_domains.clear();
        for h in BUILTIN_TEST_MALWARE_HOSTS {
            self.malware_domains.insert((*h).to_string());
        }
        for (domain, kind) in entries {
            let clean = normalize_domain(&domain);
            if clean.is_empty() {
                continue;
            }
            if kind == "phishing" {
                self.phishing_domains.insert(clean);
            } else {
                self.malware_domains.insert(clean);
            }
        }
        self.last_updated = last_updated;
    }

    pub fn counts(&self) -> (usize, usize) {
        (self.malware_domains.len(), self.phishing_domains.len())
    }

    pub fn allow_bypass_once(&mut self, raw_url: &str) {
        let key = raw_url.trim().trim_end_matches('/').to_string();
        if !key.is_empty() {
            self.session_bypasses.insert(key);
        }
    }

    pub fn is_bypassed(&self, raw_url: &str) -> bool {
        let key = raw_url.trim().trim_end_matches('/');
        self.session_bypasses.contains(key)
    }

    fn matches_set(host: &str, set: &HashSet<String>) -> bool {
        if set.contains(host) {
            return true;
        }
        let mut rem = host;
        while let Some(idx) = rem.find('.') {
            rem = &rem[idx + 1..];
            if set.contains(rem) {
                return true;
            }
        }
        false
    }

    pub fn check_url(&self, raw_url: &str) -> Option<ThreatHit> {
        let trimmed = raw_url.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("luma://")
            || trimmed.eq_ignore_ascii_case("about:blank")
        {
            return None;
        }
        if self.is_bypassed(trimmed) {
            return None;
        }

        let lower = trimmed.to_ascii_lowercase();

        // 1. Block exploit URI schemes & top-level data:text/html phishing redirects
        if let Some((scheme, _)) = lower.split_once(':') {
            if DANGEROUS_EXPLOIT_SCHEMES.contains(&scheme) {
                return Some(ThreatHit {
                    kind: "dangerous".into(),
                    reason: format!("Blocked dangerous system protocol handler ({}:).", scheme),
                    url: trimmed.to_string(),
                });
            }
            if scheme == "data" && (lower.contains("text/html") || lower.contains("javascript")) {
                return Some(ThreatHit {
                    kind: "phishing".into(),
                    reason: "Blocked suspicious top-level data:HTML redirect often used for credential phishing.".into(),
                    url: trimmed.to_string(),
                });
            }
        }

        let Ok(parsed) = Url::parse(trimmed) else {
            return None;
        };

        // 2. Credential-in-URL phishing trap (embedded userinfo before '@' in HTTP/HTTPS URL)
        if matches!(parsed.scheme(), "http" | "https") && !parsed.username().is_empty() {
            return Some(ThreatHit {
                kind: "phishing".into(),
                reason: "This link embeds a fake domain before '@' to disguise its real destination.".into(),
                url: trimmed.to_string(),
            });
        }

        let Some(host_raw) = parsed.host_str() else {
            return None;
        };
        let host = normalize_domain(host_raw);
        if crate::shield::is_local_or_lan_host(&host) {
            return None;
        }

        // 3. Official Google Safe Browsing test page paths
        if host == "testsafebrowsing.appspot.com" {
            let path = parsed.path().to_ascii_lowercase();
            if path.contains("malware") || path.contains("unwanted") {
                return Some(ThreatHit {
                    kind: "malware".into(),
                    reason: "Google Safe Browsing test malware page blocked by Luma Safe Browsing.".into(),
                    url: trimmed.to_string(),
                });
            }
            if path.contains("phishing") || path.contains("social") {
                return Some(ThreatHit {
                    kind: "phishing".into(),
                    reason: "Google Safe Browsing test phishing page blocked by Luma Safe Browsing.".into(),
                    url: trimmed.to_string(),
                });
            }
        }

        // 4. Live Malware & Phishing domain lists (URLHaus + Phishing Army)
        if Self::matches_set(&host, &self.malware_domains) {
            return Some(ThreatHit {
                kind: "malware".into(),
                reason: format!(
                    "'{}' is listed in active malware distribution threat feeds (URLHaus).",
                    host
                ),
                url: trimmed.to_string(),
            });
        }
        if Self::matches_set(&host, &self.phishing_domains) {
            return Some(ThreatHit {
                kind: "phishing".into(),
                reason: format!(
                    "'{}' is flagged as a deceptive phishing site attempting to steal passwords or data.",
                    host
                ),
                url: trimmed.to_string(),
            });
        }

        // 5. Punycode / IDN homograph impersonation heuristic
        if host.contains("xn--") {
            let labels: Vec<&str> = host.split('.').collect();
            for brand in BUILTIN_BRAND_TARGETS {
                if labels.iter().any(|lbl| lbl.contains(brand)) {
                    return Some(ThreatHit {
                        kind: "phishing".into(),
                        reason: format!(
                            "Suspicious internationalized (Punycode) domain '{}' appears to impersonate '{}'.",
                            host, brand
                        ),
                        url: trimmed.to_string(),
                    });
                }
            }
        }

        None
    }

    pub fn check_download(&self, raw_url: &str, filename: &str) -> Option<String> {
        if let Some(hit) = self.check_url(raw_url) {
            return Some(format!("Blocked download from dangerous site: {}", hit.reason));
        }

        let lower_name = filename.trim().to_ascii_lowercase();
        let parts: Vec<&str> = lower_name.split('.').collect();
        if parts.len() >= 3 {
            let last = parts[parts.len() - 1];
            let prev = parts[parts.len() - 2];
            if EXECUTABLE_EXTS.contains(&last) && DOUBLE_EXT_BAIT.contains(&prev) {
                return Some(format!(
                    "Blocked disguised malware download '{}' (double-extension executable spoofing a .{} file).",
                    filename, prev
                ));
            }
        }

        // Block raw high-risk script/installer downloads over unencrypted HTTP (non-LAN)
        if let Ok(parsed) = Url::parse(raw_url) {
            if parsed.scheme() == "http" {
                let is_lan = parsed
                    .host_str()
                    .map(crate::shield::is_local_or_lan_host)
                    .unwrap_or(false);
                let ext = parts.last().copied().unwrap_or("");
                if !is_lan && matches!(ext, "exe" | "msi" | "bat" | "cmd" | "ps1" | "vbs" | "hta" | "scr" | "pif" | "lnk") {
                    return Some(format!(
                        "Blocked unencrypted HTTP executable download '{}'. Executables must be served over HTTPS.",
                        filename
                    ));
                }
            }
        }

        None
    }
}

pub fn apply_mark_of_the_web(path: &Path, source_url: &str) {
    #[cfg(target_os = "windows")]
    {
        use std::ffi::OsString;
        let mut ads = OsString::from(path.as_os_str());
        ads.push(":Zone.Identifier");
        // WebView2 / Chromium already writes Zone.Identifier on Windows downloads;
        // skip rewriting it to avoid triggering a redundant Windows Defender lock/rescan.
        if std::fs::metadata(&ads).is_ok() {
            return;
        }
        let clean_url: String = source_url
            .chars()
            .filter(|c| *c != '\r' && *c != '\n')
            .take(512)
            .collect();
        let content = format!("[ZoneTransfer]\r\nZoneId=3\r\nHostUrl={}\r\n", clean_url);
        let _ = std::fs::write(ads, content);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (path, source_url);
    }
}

pub fn parse_threat_feed_text(body: &str, kind: &str, max_entries: usize) -> Vec<(String, String)> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for line in body.lines() {
        if out.len() >= max_entries {
            break;
        }
        let l = line.split('#').next().unwrap_or("").trim();
        if l.is_empty() {
            continue;
        }
        let candidate = if let Some((first, rest)) = l.split_once(char::is_whitespace) {
            if first == "127.0.0.1" || first == "0.0.0.0" {
                rest.trim().split_whitespace().next().unwrap_or("")
            } else {
                first
            }
        } else {
            l
        };
        let dom = normalize_domain(candidate);
        if dom.is_empty()
            || !dom.contains('.')
            || dom == "localhost"
            || dom.contains('/')
            || dom.parse::<std::net::IpAddr>().is_ok()
        {
            continue;
        }
        if seen.insert(dom.clone()) {
            out.push((dom, kind.to_string()));
        }
    }
    out
}

pub async fn fetch_live_threat_feeds() -> Result<Vec<(String, String)>, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .user_agent("LumaBrowser/1.0")
        .build()
        .map_err(|e| e.to_string())?;

    let urlhaus = format!("https://{}{}", "urlhaus.abuse.ch", "/downloads/hostfile/");
    let phisharmy = format!(
        "https://{}{}",
        "phishing.army", "/download/phishing_army_blocklist.txt"
    );

    let (r_mal, r_phish) = tokio::join!(client.get(&urlhaus).send(), client.get(&phisharmy).send());

    let mut combined = Vec::new();
    if let Ok(resp) = r_mal {
        if resp.status().is_success() {
            if let Ok(txt) = resp.text().await {
                combined.extend(parse_threat_feed_text(&txt, "malware", 40_000));
            }
        }
    }
    if let Ok(resp) = r_phish {
        if resp.status().is_success() {
            if let Ok(txt) = resp.text().await {
                combined.extend(parse_threat_feed_text(&txt, "phishing", 40_000));
            }
        }
    }

    if combined.is_empty() {
        return Err("Could not reach threat intelligence feeds (offline or blocked)".into());
    }
    Ok(combined)
}

pub fn build_blocked_internal_url(hit: &ThreatHit) -> String {
    let q_url: String = url::form_urlencoded::byte_serialize(hit.url.as_bytes()).collect();
    let q_kind: String = url::form_urlencoded::byte_serialize(hit.kind.as_bytes()).collect();
    let q_reason: String = url::form_urlencoded::byte_serialize(hit.reason.as_bytes()).collect();
    format!(
        "luma://blocked?url={}&kind={}&reason={}",
        q_url, q_kind, q_reason
    )
}

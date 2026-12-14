use url::Url;

pub struct ShieldEngine;

impl ShieldEngine {
    pub fn maybe_upgrade_https(raw_url: &str, https_only: bool) -> String {
        if !https_only {
            return raw_url.to_string();
        }
        let Ok(mut parsed) = Url::parse(raw_url) else {
            return raw_url.to_string();
        };
        if parsed.scheme() != "http" {
            return raw_url.to_string();
        }
        if let Some(host) = parsed.host_str() {
            if is_local_or_lan_host(host) {
                return raw_url.to_string();
            }
        }
        let _ = parsed.set_scheme("https");
        parsed.to_string()
    }
}

pub fn normalize_domain(raw: &str) -> String {
    let s = raw.trim().to_ascii_lowercase();
    let s = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .unwrap_or(&s);
    let s = s.split('/').next().unwrap_or(s);
    let s = s.split(':').next().unwrap_or(s);
    let s = s.trim_start_matches("www.");
    s.trim_matches('.').to_string()
}

pub fn extract_host(raw_url: &str) -> Option<String> {
    Url::parse(raw_url)
        .ok()
        .and_then(|u| u.host_str().map(normalize_domain))
        .filter(|h| !h.is_empty())
}

pub fn is_local_or_lan_host(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    if h == "localhost"
        || h == "127.0.0.1"
        || h == "::1"
        || h == "[::1]"
        || h.ends_with(".local")
        || h.ends_with(".lan")
    {
        return true;
    }
    if let Ok(ip) = h.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_loopback() || v4.is_private() || v4.is_link_local()
            }
            std::net::IpAddr::V6(v6) => v6.is_loopback(),
        };
    }
    false
}

pub fn is_sensitive_challenge_host(host: &str) -> bool {
    let h = normalize_domain(host);
    if h.is_empty() {
        return false;
    }
    const SENSITIVE_HOSTS: &[&str] = &[
        "challenges.cloudflare.com",
        "hcaptcha.com",
        "recaptcha.net",
        "arkoselabs.com",
        "funcaptcha.com",
        "geetest.com",
        "datadome.co",
        "captcha-delivery.com",
        "perimeterx.net",
        "accounts.google.com",
        "login.microsoftonline.com",
        "login.live.com",
        "appleid.apple.com",
        "auth0.com",
        "okta.com",
    ];
    for pat in SENSITIVE_HOSTS {
        if h == *pat || h.ends_with(&format!(".{}", pat)) {
            return true;
        }
    }
    h.starts_with("challenges.") || h.starts_with("captcha.")
}

pub fn is_sensitive_challenge_or_auth_url(raw_url: &str) -> bool {
    let lower = raw_url.trim().to_ascii_lowercase();
    if lower.is_empty() || lower == "about:blank" || !lower.starts_with("http") {
        return true;
    }
    if lower.contains("/cdn-cgi/challenge")
        || lower.contains("/cdn-cgi/l/chk_")
        || lower.contains("__cf_chl_")
        || lower.contains("/sorry/")
        || lower.contains("/recaptcha/")
        || lower.contains("turnstile")
        || lower.contains("hcaptcha")
        || lower.contains("/oauth/")
        || lower.contains("/oauth2/")
    {
        return true;
    }
    if let Ok(parsed) = Url::parse(raw_url) {
        if let Some(host) = parsed.host_str() {
            if is_sensitive_challenge_host(host) {
                return true;
            }
        }
    }
    false
}

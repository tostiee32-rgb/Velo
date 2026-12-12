use std::collections::HashSet;
use url::Url;

const DEFAULT_BLOCKED_DOMAINS: &[&str] = &[
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "adservice.google.com",
    "pagead2.googlesyndication.com",
    "adnxs.com",
    "adsrvr.org",
    "advertising.com",
    "amazon-adsystem.com",
    "criteo.com",
    "criteo.net",
    "outbrain.com",
    "taboola.com",
    "pubmatic.com",
    "rubiconproject.com",
    "openx.net",
    "casalemedia.com",
    "indexww.com",
    "smartadserver.com",
    "adform.net",
    "adroll.com",
    "media.net",
    "mgid.com",
    "revcontent.com",
    "sharethrough.com",
    "triplelift.com",
    "yieldmo.com",
    "zemanta.com",
    "bidswitch.net",
    "lijit.com",
    "moatads.com",
    "serving-sys.com",
    "flashtalking.com",
    "innovid.com",
    "teads.tv",
    "spotxchange.com",
    "33across.com",
    "sonobi.com",
    "gumgum.com",
    "kargo.com",
    "popads.net",
    "popcash.net",
    "propellerads.com",
    "adsterra.com",
    "clickadu.com",
    "hilltopads.net",
    "admaven.com",
    "google-analytics.com",
    "googletagmanager.com",
    "analytics.google.com",
    "scorecardresearch.com",
    "quantserve.com",
    "hotjar.com",
    "fullstory.com",
    "mouseflow.com",
    "crazyegg.com",
    "mixpanel.com",
    "segment.io",
    "segment.com",
    "amplitude.com",
    "heap.io",
    "clarity.ms",
    "newrelic.com",
    "nr-data.net",
    "bugsnag.com",
    "sentry-cdn.com",
    "branch.io",
    "appsflyer.com",
    "adjust.com",
    "kochava.com",
    "chartbeat.com",
    "chartbeat.net",
    "parsely.com",
    "omtrdc.net",
    "demdex.net",
    "krxd.net",
    "bluekai.com",
    "exelator.com",
    "rlcdn.com",
    "tapad.com",
    "adsymptotic.com",
    "bat.bing.com",
    "connect.facebook.net",
    "pixel.facebook.com",
    "analytics.tiktok.com",
    "ads-twitter.com",
    "analytics.twitter.com",
    "px.ads.linkedin.com",
    "snap.licdn.com",
    "ct.pinterest.com",
    "alb.reddit.com",
];

#[derive(Debug, Clone)]
pub struct ShieldEngine {
    blocked_domains: HashSet<String>,
    whitelist: HashSet<String>,
}

impl ShieldEngine {
    pub fn new(custom_rules: &[String], whitelist: &[String]) -> Self {
        let mut blocked_domains: HashSet<String> = DEFAULT_BLOCKED_DOMAINS
            .iter()
            .map(|d| d.to_ascii_lowercase())
            .collect();
        for rule in custom_rules {
            let cleaned = normalize_domain(rule);
            if !cleaned.is_empty() {
                blocked_domains.insert(cleaned);
            }
        }
        let whitelist = whitelist
            .iter()
            .map(|d| normalize_domain(d))
            .filter(|d| !d.is_empty())
            .collect();
        Self {
            blocked_domains,
            whitelist,
        }
    }

    pub fn update_rules(&mut self, custom_rules: &[String], whitelist: &[String]) {
        *self = Self::new(custom_rules, whitelist);
    }

    pub fn is_whitelisted(&self, host: &str) -> bool {
        let host = normalize_domain(host);
        if host.is_empty() {
            return false;
        }
        self.matches_set(&host, &self.whitelist)
    }

    pub fn should_block_url(&self, raw_url: &str, page_host: Option<&str>) -> bool {
        if let Some(ph) = page_host {
            if self.is_whitelisted(ph) {
                return false;
            }
        }
        let Ok(parsed) = Url::parse(raw_url) else {
            return false;
        };
        let Some(host) = parsed.host_str() else {
            return false;
        };
        let host_norm = normalize_domain(host);
        if self.is_whitelisted(&host_norm) {
            return false;
        }
        self.matches_set(&host_norm, &self.blocked_domains)
    }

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

    fn matches_set(&self, host: &str, set: &HashSet<String>) -> bool {
        if set.contains(host) {
            return true;
        }
        let mut remainder = host;
        while let Some(idx) = remainder.find('.') {
            remainder = &remainder[idx + 1..];
            if set.contains(remainder) {
                return true;
            }
        }
        false
    }

    pub fn cosmetic_injection_script(&self) -> String {
        let mut domains: Vec<&String> = self.blocked_domains.iter().collect();
        domains.sort();
        let domains_json = serde_json::to_string(&domains).unwrap_or_else(|_| "[]".into());

        format!(
            r#"(function(){{
  if (window.__veloShieldLoaded) return;
  window.__veloShieldLoaded = true;
  try {{
    const style = document.createElement('style');
    style.id = '__velo_shield_css';
    style.textContent = `
      ins.adsbygoogle,
      iframe[src*="doubleclick.net"],
      iframe[src*="googlesyndication.com"],
      iframe[src*="adnxs.com"],
      iframe[src*="taboola.com"],
      iframe[src*="outbrain.com"],
      div[id^="google_ads_iframe"],
      div[id^="div-gpt-ad"],
      .adsbygoogle,
      [data-ad-slot],
      [data-google-query-id],
      .taboola-container,
      .OUTBRAIN {{
        display: none !important;
        visibility: hidden !important;
        height: 0 !important;
        min-height: 0 !important;
      }}
    `;
    (document.head || document.documentElement).appendChild(style);

    const blocked = new Set({domains});
    const isBlockedUrl = (u) => {{
      try {{
        const host = new URL(u, location.href).hostname.toLowerCase();
        const parts = host.split('.');
        for (let i = 0; i < parts.length - 1; i++) {{
          if (blocked.has(parts.slice(i).join('.'))) return true;
        }}
      }} catch (_) {{}}
      return false;
    }};

    const origFetch = window.fetch;
    if (origFetch) {{
      window.fetch = function(input, init) {{
        const u = typeof input === 'string' ? input : (input && input.url);
        if (u && isBlockedUrl(u)) {{
          return Promise.resolve(new Response('', {{ status: 204 }}));
        }}
        return origFetch.apply(this, arguments);
      }};
    }}

    if (navigator.sendBeacon) {{
      const origBeacon = navigator.sendBeacon.bind(navigator);
      navigator.sendBeacon = function(u, data) {{
        if (u && isBlockedUrl(u)) return true;
        return origBeacon(u, data);
      }};
    }}
  }} catch (_) {{}}
}})();"#,
            domains = domains_json
        )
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

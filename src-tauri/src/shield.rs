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
    feed_domains: HashSet<String>,
    whitelist: HashSet<String>,
    pub feed_last_updated: i64,
}

impl ShieldEngine {
    pub fn new(custom_rules: &[String], whitelist: &[String]) -> Self {
        Self::new_with_feed(custom_rules, whitelist, Vec::new(), 0)
    }

    pub fn new_with_feed(
        custom_rules: &[String],
        whitelist: &[String],
        feed_list: Vec<String>,
        feed_last_updated: i64,
    ) -> Self {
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
        let feed_domains: HashSet<String> = feed_list
            .into_iter()
            .map(|d| normalize_domain(&d))
            .filter(|d| !d.is_empty())
            .collect();
        let whitelist = whitelist
            .iter()
            .map(|d| normalize_domain(d))
            .filter(|d| !d.is_empty())
            .collect();
        Self {
            blocked_domains,
            feed_domains,
            whitelist,
            feed_last_updated,
        }
    }

    pub fn update_rules(&mut self, custom_rules: &[String], whitelist: &[String]) {
        let existing_feed = std::mem::take(&mut self.feed_domains);
        let ts = self.feed_last_updated;
        let mut next = Self::new(custom_rules, whitelist);
        next.feed_domains = existing_feed;
        next.feed_last_updated = ts;
        *self = next;
    }

    pub fn load_feed_domains(&mut self, domains: Vec<String>, ts: i64) {
        self.feed_domains = domains
            .into_iter()
            .map(|d| normalize_domain(&d))
            .filter(|d| !d.is_empty())
            .collect();
        self.feed_last_updated = ts;
    }

    pub fn total_rules_count(&self) -> usize {
        self.blocked_domains.len() + self.feed_domains.len()
    }

    pub fn is_whitelisted(&self, host: &str) -> bool {
        let host = normalize_domain(host);
        if host.is_empty() {
            return false;
        }
        self.matches_set(&host, &self.whitelist)
    }

    pub fn should_block_url(&self, raw_url: &str, page_host: Option<&str>) -> bool {
        if is_sensitive_challenge_or_auth_url(raw_url) {
            return false;
        }
        if let Some(ph) = page_host {
            if self.is_whitelisted(ph) || is_sensitive_challenge_host(ph) {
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
        if self.is_whitelisted(&host_norm) || is_sensitive_challenge_host(&host_norm) {
            return false;
        }
        self.matches_set(&host_norm, &self.blocked_domains)
            || self.matches_set(&host_norm, &self.feed_domains)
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

    pub fn cosmetic_css() -> &'static str {
        r#"
      ins.adsbygoogle,
      div:has(> ins.adsbygoogle),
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
      .OUTBRAIN,
      #player-ads,
      #masthead-ad,
      #offer-module,
      ytd-ad-slot-renderer,
      ytd-banner-promo-renderer,
      ytd-statement-banner-renderer,
      ytd-brand-video-shelf-renderer,
      ytd-brand-video-singleton-renderer,
      ytd-promoted-sparkles-web-renderer,
      ytd-promoted-sparkles-text-search-renderer,
      ytd-promoted-video-renderer,
      ytd-compact-promoted-video-renderer,
      ytd-display-ad-renderer,
      ytd-in-feed-ad-layout-renderer,
      ytd-action-companion-ad-renderer,
      ytd-companion-slot-renderer,
      ytd-merch-shelf-renderer,
      ytd-primetime-promo-renderer,
      ytd-engagement-panel-section-list-renderer[target-id="engagement-panel-ads"],
      ytd-rich-item-renderer:has(ytd-ad-slot-renderer),
      ytd-rich-item-renderer:has(ytd-in-feed-ad-layout-renderer),
      ytd-rich-item-renderer:has(ytd-display-ad-renderer),
      ytd-rich-item-renderer:has(ytd-promoted-sparkles-web-renderer),
      ytd-rich-item-renderer:has(ytd-ad-inline-playback-meta-block),
      ytd-rich-section-renderer:has(ytd-statement-banner-renderer),
      ytd-rich-section-renderer:has(ytd-ad-slot-renderer),
      ytd-rich-section-renderer:has(ytd-brand-video-shelf-renderer),
      ytd-rich-section-renderer:has(ytd-brand-video-singleton-renderer),
      ytd-item-section-renderer:has(> #contents > ytd-ad-slot-renderer),
      ytd-item-section-renderer:has(> #contents > ytd-promoted-sparkles-web-renderer),
      ytd-video-renderer:has(ytd-ad-slot-renderer),
      ytd-enforcement-message-view-model,
      tp-yt-paper-dialog:has(ytd-enforcement-message-view-model),
      .ytp-ad-module,
      .ytp-ad-overlay-container,
      .ytp-ad-text-overlay,
      .ytp-featured-product,
      .ytd-mealbar-promo-renderer,
      [aria-label="Sponsored"],
      [data-testid="ad-slot"] {
        display: none !important;
        visibility: hidden !important;
        height: 0 !important;
        min-height: 0 !important;
        margin: 0 !important;
        padding: 0 !important;
        border: none !important;
      }
    "#
    }

    pub fn complete_extra_css() -> &'static str {
        r#"
      [class*="ad-banner"],
      [class*="ad_banner"],
      [id*="ad-banner"],
      [id*="ad_banner"],
      [class*="sponsored-content"],
      [data-ad-unit],
      [data-ad-client],
      iframe[id*="google_ads"],
      iframe[name*="google_ads"] {
        display: none !important;
        visibility: hidden !important;
        height: 0 !important;
        min-height: 0 !important;
      }
    "#
    }

    pub fn document_start_adblock_script(mode: u8, source: &str) -> String {
        // Mode 0 = No filtering, Mode 1 = Basic (network only, no cosmetic/DOM stripping)
        if mode < 2 {
            return String::new();
        }
        let css_full = if mode >= 3 {
            format!("{}\n{}", Self::cosmetic_css(), Self::complete_extra_css())
        } else {
            Self::cosmetic_css().to_string()
        };
        let css_json = serde_json::to_string(&css_full).unwrap_or_else(|_| "\"\"".into());
        let mode_num = mode;
        let src_tag = if source == "ext" { "ext" } else { "shield" };
        format!(
            r#"(function(){{
  if (window.__veloShieldDocStart) return;
  window.__veloShieldDocStart = true;
  const MODE = {mode};

  const host = (location.hostname || '').toLowerCase();
  if (/(cloudflare|hcaptcha|recaptcha|arkoselabs|funcaptcha|accounts\.google|login\.microsoftonline|appleid\.apple)/.test(host)) return;

  // Batched, zero-flicker ad-block counter reporter -> updates uBlock Lite icon badge live
  let pendingCount = 0;
  let flushTimer = null;
  const countedNodes = new WeakSet();

  const reportBlocked = (n) => {{
    if (!n || n <= 0) return;
    pendingCount += n;
    if (flushTimer) return;
    flushTimer = setTimeout(() => {{
      const delta = pendingCount;
      pendingCount = 0;
      flushTimer = null;
      if (delta <= 0) return;
      try {{
        const orig = document.title;
        document.title = '__VELO_BLOCKED__{src}:' + delta;
        setTimeout(() => {{ try {{ document.title = orig; }} catch(_) {{}} }}, 10);
      }} catch (_) {{}}
    }}, 420);
  }};

  const CSS_TEXT = {css};
  const ensureStyle = () => {{
    try {{
      if (document.getElementById('__velo_shield_css')) return;
      const target = document.head || document.documentElement;
      if (!target) return;
      const s = document.createElement('style');
      s.id = '__velo_shield_css';
      s.textContent = CSS_TEXT;
      target.appendChild(s);
    }} catch (_) {{}}
  }};
  ensureStyle();
  if (document.readyState === 'loading') {{
    document.addEventListener('DOMContentLoaded', ensureStyle, {{ once: true }});
  }}

  const AD_HOST_RE = /(?:^|[./])(doubleclick\.net|googlesyndication\.com|googleadservices\.com|adservice\.google\.com|pagead2\.googlesyndication\.com|adnxs\.com|adsrvr\.org|amazon-adsystem\.com|criteo\.(?:com|net)|outbrain\.com|taboola\.com|pubmatic\.com|rubiconproject\.com|openx\.net|casalemedia\.com|indexww\.com|adform\.net|adroll\.com|media\.net|mgid\.com|revcontent\.com|popads\.net|popcash\.net|propellerads\.com|adsterra\.com|clickadu\.com|admaven\.com|google-analytics\.com|googletagmanager\.com|analytics\.google\.com|scorecardresearch\.com|hotjar\.com|fullstory\.com|clarity\.ms|bat\.bing\.com|pixel\.facebook\.com|analytics\.tiktok\.com)(?:[/:?]|$)/i;

  const GENERIC_AD_SEL = MODE >= 3
    ? 'ins.adsbygoogle, iframe[src*="doubleclick.net"], iframe[src*="googlesyndication.com"], iframe[src*="adnxs.com"], iframe[src*="taboola.com"], iframe[src*="outbrain.com"], div[id^="google_ads_iframe"], div[id^="div-gpt-ad"], [data-ad-slot], [data-google-query-id], .taboola-container, .OUTBRAIN, [class*="ad-banner"], [id*="ad-banner"], [data-ad-unit]'
    : 'ins.adsbygoogle, iframe[src*="doubleclick.net"], iframe[src*="googlesyndication.com"], iframe[src*="adnxs.com"], iframe[src*="taboola.com"], iframe[src*="outbrain.com"], div[id^="google_ads_iframe"], div[id^="div-gpt-ad"], [data-ad-slot], [data-google-query-id], .taboola-container, .OUTBRAIN';

  const scanAndCleanGeneric = () => {{
    let hits = 0;
    try {{
      document.querySelectorAll('script[src], iframe[src], img[src]').forEach((el) => {{
        if (countedNodes.has(el)) return;
        const src = el.getAttribute('src') || '';
        if (src && AD_HOST_RE.test(src)) {{
          countedNodes.add(el);
          hits++;
          if (el.tagName === 'IFRAME' || el.tagName === 'IMG') {{
            el.remove();
          }} else if (el.tagName === 'SCRIPT') {{
            el.type = 'javascript/blocked';
            el.remove();
          }}
        }}
      }});
      document.querySelectorAll(GENERIC_AD_SEL).forEach((el) => {{
        if (countedNodes.has(el)) return;
        countedNodes.add(el);
        hits++;
        el.remove();
      }});
    }} catch (_) {{}}
    if (hits > 0) reportBlocked(hits);
  }};

  const isYouTube = /(^|\.)youtube\.com$/.test(host);

  if (isYouTube) {{
    const stripYtAdsObj = (obj) => {{
      if (!obj || typeof obj !== 'object') return obj;
      let removed = 0;
      try {{
        if (Array.isArray(obj.adPlacements) && obj.adPlacements.length) {{
          removed += obj.adPlacements.length;
          obj.adPlacements = [];
        }}
        if (Array.isArray(obj.playerAds) && obj.playerAds.length) {{
          removed += obj.playerAds.length;
          obj.playerAds = [];
        }}
        if (Array.isArray(obj.adSlots) && obj.adSlots.length) {{
          removed += obj.adSlots.length;
          obj.adSlots = [];
        }}
        if (obj.playerResponse && typeof obj.playerResponse === 'object') {{
          const pr = obj.playerResponse;
          if (Array.isArray(pr.adPlacements) && pr.adPlacements.length) {{ removed += pr.adPlacements.length; pr.adPlacements = []; }}
          if (Array.isArray(pr.playerAds) && pr.playerAds.length) {{ removed += pr.playerAds.length; pr.playerAds = []; }}
          if (Array.isArray(pr.adSlots) && pr.adSlots.length) {{ removed += pr.adSlots.length; pr.adSlots = []; }}
        }}
      }} catch (_) {{}}
      if (removed > 0) reportBlocked(removed);
      return obj;
    }};

    try {{
      const origParse = JSON.parse;
      JSON.parse = function(text, reviver) {{
        const res = origParse.call(this, text, reviver);
        if (res && typeof res === 'object' && ('adPlacements' in res || 'playerAds' in res || 'adSlots' in res || res.playerResponse)) {{
          stripYtAdsObj(res);
        }}
        return res;
      }};
    }} catch (_) {{}}

    try {{
      const origJson = Response.prototype.json;
      Response.prototype.json = function() {{
        return origJson.apply(this, arguments).then((data) => stripYtAdsObj(data));
      }};
    }} catch (_) {{}}

    const purgeYtAdNodes = () => {{
      ensureStyle();
      let hits = 0;
      try {{
        document.querySelectorAll(
          'ytd-ad-slot-renderer, ytd-in-feed-ad-layout-renderer, ytd-display-ad-renderer, ytd-promoted-sparkles-web-renderer, ytd-banner-promo-renderer, ytd-statement-banner-renderer, ytd-brand-video-shelf-renderer, #masthead-ad, #player-ads'
        ).forEach((el) => {{
          const cell = el.closest('ytd-rich-item-renderer, ytd-rich-section-renderer, ytd-video-renderer');
          const target = cell || el;
          if (!countedNodes.has(target)) {{
            countedNodes.add(target);
            hits++;
          }}
          target.remove();
        }});

        document.querySelectorAll('tp-yt-paper-dialog').forEach((dlg) => {{
          if (dlg.querySelector('ytd-enforcement-message-view-model')) {{
            dlg.remove();
            const backdrop = document.querySelector('tp-yt-iron-overlay-backdrop');
            if (backdrop) backdrop.remove();
          }}
        }});

        const skip = document.querySelector('.ytp-skip-ad-button, .ytp-ad-skip-button, .ytp-ad-skip-button-modern');
        if (skip) {{
          skip.click();
          hits++;
        }}
        const adPlayer = document.querySelector('.ad-showing video');
        if (adPlayer && isFinite(adPlayer.duration) && adPlayer.duration > 0) {{
          adPlayer.muted = true;
          adPlayer.currentTime = adPlayer.duration;
          if (!countedNodes.has(adPlayer)) {{
            countedNodes.add(adPlayer);
            hits++;
          }}
        }}
      }} catch (_) {{}}
      if (hits > 0) reportBlocked(hits);
    }};

    let scheduled = false;
    const schedulePurge = () => {{
      if (scheduled) return;
      scheduled = true;
      requestAnimationFrame(() => {{
        scheduled = false;
        purgeYtAdNodes();
        scanAndCleanGeneric();
      }});
    }};

    const startObserver = () => {{
      purgeYtAdNodes();
      scanAndCleanGeneric();
      if (window.__veloYtObs) return;
      const obs = new MutationObserver(schedulePurge);
      obs.observe(document.documentElement, {{ childList: true, subtree: true }});
      window.__veloYtObs = obs;
      window.addEventListener('yt-navigate-finish', schedulePurge);
      setInterval(() => {{
        const skip = document.querySelector('.ytp-skip-ad-button, .ytp-ad-skip-button, .ytp-ad-skip-button-modern');
        if (skip) {{ skip.click(); reportBlocked(1); }}
        const adPlayer = document.querySelector('.ad-showing video');
        if (adPlayer && isFinite(adPlayer.duration) && adPlayer.duration > 0) {{
          adPlayer.muted = true;
          adPlayer.currentTime = adPlayer.duration;
        }}
      }}, 350);
    }};

    if (document.readyState === 'loading') {{
      document.addEventListener('DOMContentLoaded', startObserver, {{ once: true }});
    }} else {{
      startObserver();
    }}
  }} else {{
    let scheduled = false;
    const scheduleClean = () => {{
      if (scheduled) return;
      scheduled = true;
      requestAnimationFrame(() => {{
        scheduled = false;
        scanAndCleanGeneric();
      }});
    }};
    const startGeneric = () => {{
      scanAndCleanGeneric();
      if (window.__veloGenObs) return;
      const obs = new MutationObserver(scheduleClean);
      obs.observe(document.documentElement, {{ childList: true, subtree: true }});
      window.__veloGenObs = obs;
    }};
    if (document.readyState === 'loading') {{
      document.addEventListener('DOMContentLoaded', startGeneric, {{ once: true }});
    }} else {{
      startGeneric();
    }}
  }}
}})();"#,
            mode = mode_num,
            src = src_tag,
            css = css_json
        )
    }

    pub fn cosmetic_injection_script(&self) -> String {
        Self::document_start_adblock_script(2, "shield")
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


pub fn parse_adblock_domain_list(body: &str, max_entries: usize) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for line in body.lines() {
        if out.len() >= max_entries {
            break;
        }
        let l = line.split('#').next().unwrap_or("").trim();
        if l.is_empty() || l.starts_with('!') || l.starts_with('[') {
            continue;
        }
        let raw = if let Some(rest) = l.strip_prefix("||") {
            rest.split('^').next().unwrap_or("")
        } else if let Some((first, rest)) = l.split_once(char::is_whitespace) {
            if first == "127.0.0.1" || first == "0.0.0.0" {
                rest.trim().split_whitespace().next().unwrap_or("")
            } else {
                first
            }
        } else {
            l
        };
        let dom = normalize_domain(raw);
        if dom.is_empty()
            || !dom.contains('.')
            || dom == "localhost"
            || dom.contains('/')
            || dom.contains('*')
            || is_sensitive_challenge_host(&dom)
        {
            continue;
        }
        if seen.insert(dom.clone()) {
            out.push(dom);
        }
    }
    out
}

/// Fetches uBlock-compatible open-source ad & tracker domain lists (Peter Lowe's + HaGeZi Light).
pub async fn fetch_live_adblock_lists() -> Result<Vec<String>, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(14))
        .user_agent("VeloBrowser/1.0")
        .build()
        .map_err(|e| e.to_string())?;

    let pgl = format!(
        "https://{}{}",
        "pgl.yoyo.org", "/adservers/serverlist.php?hostformat=nohtml&showintro=0&mimetype=plaintext"
    );
    let hagezi = format!(
        "https://{}{}",
        "raw.githubusercontent.com", "/hagezi/dns-blocklists/main/domains/light.txt"
    );

    let (r1, r2) = tokio::join!(client.get(&pgl).send(), client.get(&hagezi).send());
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for resp_res in [r1, r2] {
        if let Ok(resp) = resp_res {
            if resp.status().is_success() {
                if let Ok(txt) = resp.text().await {
                    for d in parse_adblock_domain_list(&txt, 45_000) {
                        if seen.insert(d.clone()) {
                            out.push(d);
                        }
                    }
                }
            }
        }
    }

    if out.is_empty() {
        return Err("Could not reach adblock filter lists (offline or blocked)".into());
    }
    Ok(out)
}

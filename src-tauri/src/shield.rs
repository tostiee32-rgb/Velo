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
      ad-slot-renderer,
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
      ytd-rich-item-renderer:has(ad-slot-renderer),
      ytd-rich-item-renderer:has(ytd-in-feed-ad-layout-renderer),
      ytd-rich-item-renderer:has(ytd-display-ad-renderer),
      ytd-rich-item-renderer:has(ytd-promoted-sparkles-web-renderer),
      ytd-rich-item-renderer:has(ytd-ad-inline-playback-meta-block),
      ytd-rich-item-renderer:has(feed-ad-metadata-view-model),
      ytd-rich-item-renderer:has(ad-avatar-lockup-view-model),
      ytd-rich-item-renderer:has(yt-ad-badge-view-model),
      ytd-rich-item-renderer:has([aria-label="Sponsored"]),
      ytd-rich-item-renderer:has(> #content:empty),
      ytd-rich-section-renderer:has(ytd-statement-banner-renderer),
      ytd-rich-section-renderer:has(ytd-ad-slot-renderer),
      ytd-rich-section-renderer:has(ad-slot-renderer),
      ytd-rich-section-renderer:has(ytd-brand-video-shelf-renderer),
      ytd-rich-section-renderer:has(ytd-brand-video-singleton-renderer),
      ytd-rich-section-renderer:has(ytd-banner-promo-renderer),
      ytd-item-section-renderer:has(> #contents > ytd-ad-slot-renderer),
      ytd-item-section-renderer:has(> #contents > ytd-promoted-sparkles-web-renderer),
      ytd-item-section-renderer:has(> #contents > ytd-promoted-sparkles-text-search-renderer),
      ytd-video-renderer:has(ytd-ad-slot-renderer),
      ytd-enforcement-message-view-model,
      tp-yt-paper-dialog:has(ytd-enforcement-message-view-model),
      .ytp-ad-module,
      .ytp-ad-overlay-container,
      .ytp-ad-text-overlay,
      .ytp-featured-product,
      .ytd-mealbar-promo-renderer,
      ytd-ad-inline-playback-meta-block,
      feed-ad-metadata-view-model,
      ad-avatar-lockup-view-model,
      yt-ad-badge-view-model,
      [aria-label="Sponsored"],
      [data-testid="ad-slot"] {
        display: none !important;
        visibility: hidden !important;
        width: 0 !important;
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

    pub fn document_start_adblock_script(mode: u8, source: &str, bridge_token: &str) -> String {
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
        let tok_clean: String = bridge_token.chars().filter(|c| c.is_ascii_alphanumeric()).take(32).collect();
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
        document.title = '__VELO_SIG_{tok}__BLOCKED__{src}:' + delta;
        setTimeout(() => {{ try {{ document.title = orig; }} catch(_) {{}} }}, 10);
      }} catch (_) {{}}
    }}, 420);
  }};

  const CSS_TEXT = {css};
  const ensureStyle = () => {{
    try {{
      if (document.getElementById('__velo_shield_css')) return true;
      const target = document.head || document.documentElement;
      if (!target) return false;
      const s = document.createElement('style');
      s.id = '__velo_shield_css';
      s.textContent = CSS_TEXT;
      target.appendChild(s);
      return true;
    }} catch (_) {{ return false; }}
  }};
  if (!ensureStyle()) {{
    try {{
      const docObs = new MutationObserver(() => {{
        if (ensureStyle()) docObs.disconnect();
      }});
      docObs.observe(document, {{ childList: true, subtree: true }});
      document.addEventListener('DOMContentLoaded', () => {{ ensureStyle(); try {{ docObs.disconnect(); }} catch (_) {{}} }}, {{ once: true }});
    }} catch (_) {{
      document.addEventListener('DOMContentLoaded', ensureStyle, {{ once: true }});
    }}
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
    const AD_RENDERER_KEYS = new Set([
      'adSlotRenderer',
      'inFeedAdLayoutRenderer',
      'displayAdRenderer',
      'promotedSparklesWebRenderer',
      'promotedSparklesTextSearchRenderer',
      'promotedVideoRenderer',
      'compactPromotedVideoRenderer',
      'brandVideoShelfRenderer',
      'brandVideoSingletonRenderer',
      'statementBannerRenderer',
      'bannerPromoRenderer',
      'primetimePromoRenderer',
      'actionCompanionAdRenderer',
      'companionSlotRenderer',
      'videoDisplayFullViewModel',
      'feedAdMetadataViewModel',
    ]);

    const isAdContainerItem = (item) => {{
      if (!item || typeof item !== 'object') return false;
      for (const k of Object.keys(item)) {{
        if (AD_RENDERER_KEYS.has(k)) return true;
      }}
      const ri = item.richItemRenderer;
      if (ri && ri.content && typeof ri.content === 'object') {{
        for (const k of Object.keys(ri.content)) {{
          if (AD_RENDERER_KEYS.has(k)) return true;
        }}
      }}
      const rs = item.richSectionRenderer;
      if (rs && rs.content && typeof rs.content === 'object') {{
        for (const k of Object.keys(rs.content)) {{
          if (AD_RENDERER_KEYS.has(k)) return true;
        }}
      }}
      const isec = item.itemSectionRenderer;
      if (isec && Array.isArray(isec.contents) && isec.contents.length === 1 && isAdContainerItem(isec.contents[0])) {{
        return true;
      }}
      return false;
    }};

    // Recursively scrub both player ads AND feed/grid/search adSlotRenderer entries
    // BEFORE YouTube Polymer creates broken grid rows with empty slots!
    const pruneYtDataDeep = (node, depth) => {{
      if (!node || typeof node !== 'object' || depth > 14) return 0;
      let removed = 0;

      if (Array.isArray(node)) {{
        for (let i = node.length - 1; i >= 0; i--) {{
          const el = node[i];
          if (isAdContainerItem(el)) {{
            node.splice(i, 1);
            removed++;
          }} else if (el && typeof el === 'object') {{
            removed += pruneYtDataDeep(el, depth + 1);
          }}
        }}
        return removed;
      }}

      if (Array.isArray(node.adPlacements) && node.adPlacements.length) {{
        removed += node.adPlacements.length;
        node.adPlacements = [];
      }}
      if (Array.isArray(node.playerAds) && node.playerAds.length) {{
        removed += node.playerAds.length;
        node.playerAds = [];
      }}
      if (Array.isArray(node.adSlots) && node.adSlots.length) {{
        removed += node.adSlots.length;
        node.adSlots = [];
      }}
      if (node.masthead && typeof node.masthead === 'object') {{
        delete node.masthead;
        removed++;
      }}

      const recurseKeys = [
        'playerResponse',
        'contents',
        'twoColumnBrowseResultsRenderer',
        'twoColumnSearchResultsRenderer',
        'twoColumnWatchNextResults',
        'primaryContents',
        'secondaryResults',
        'sectionListRenderer',
        'richGridRenderer',
        'itemSectionRenderer',
        'tabRenderer',
        'tabs',
        'content',
        'results',
        'onResponseReceivedActions',
        'onResponseReceivedEndpoints',
        'appendContinuationItemsAction',
        'reloadContinuationItemsCommand',
        'continuationItems',
        'engagementPanels',
      ];
      for (const k of recurseKeys) {{
        const v = node[k];
        if (v && typeof v === 'object') {{
          removed += pruneYtDataDeep(v, depth + 1);
        }}
      }}
      return removed;
    }};

    const stripYtAdsObj = (obj) => {{
      if (!obj || typeof obj !== 'object') return obj;
      try {{
        const removed = pruneYtDataDeep(obj, 0);
        if (removed > 0) reportBlocked(Math.min(removed, 2));
      }} catch (_) {{}}
      return obj;
    }};

    // Trap window.ytInitialData & window.ytInitialPlayerResponse BEFORE YouTube parses them!
    try {{
      let _ytInitData = window.ytInitialData;
      if (_ytInitData) stripYtAdsObj(_ytInitData);
      Object.defineProperty(window, 'ytInitialData', {{
        configurable: true,
        get() {{ return _ytInitData; }},
        set(v) {{ _ytInitData = stripYtAdsObj(v); }},
      }});
    }} catch (_) {{}}

    try {{
      let _ytInitPlayer = window.ytInitialPlayerResponse;
      if (_ytInitPlayer) stripYtAdsObj(_ytInitPlayer);
      Object.defineProperty(window, 'ytInitialPlayerResponse', {{
        configurable: true,
        get() {{ return _ytInitPlayer; }},
        set(v) {{ _ytInitPlayer = stripYtAdsObj(v); }},
      }});
    }} catch (_) {{}}

    try {{
      const origParse = JSON.parse;
      JSON.parse = function(text, reviver) {{
        const res = origParse.call(this, text, reviver);
        if (
          res &&
          typeof res === 'object' &&
          ('adPlacements' in res ||
            'playerAds' in res ||
            'adSlots' in res ||
            'playerResponse' in res ||
            'onResponseReceivedActions' in res ||
            'contents' in res)
        ) {{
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

    const YT_AD_NODE_SEL = [
      'ytd-ad-slot-renderer',
      'ad-slot-renderer',
      'ytd-in-feed-ad-layout-renderer',
      'ytd-display-ad-renderer',
      'ytd-promoted-sparkles-web-renderer',
      'ytd-promoted-sparkles-text-search-renderer',
      'ytd-promoted-video-renderer',
      'ytd-compact-promoted-video-renderer',
      'ytd-banner-promo-renderer',
      'ytd-statement-banner-renderer',
      'ytd-brand-video-shelf-renderer',
      'ytd-brand-video-singleton-renderer',
      'ytd-primetime-promo-renderer',
      'ytd-companion-slot-renderer',
      'ytd-action-companion-ad-renderer',
      'ytd-ad-inline-playback-meta-block',
      'feed-ad-metadata-view-model',
      'ad-avatar-lockup-view-model',
      'yt-ad-badge-view-model',
      '#masthead-ad',
      '#player-ads',
    ].join(', ');

    // Rebalance ytd-rich-grid-row containers so removing an ad card NEVER leaves an empty slot at row end!
    const rebalanceYtGridRows = () => {{
      try {{
        document.querySelectorAll('ytd-rich-grid-renderer').forEach((grid) => {{
          const container = grid.querySelector(':scope > #contents');
          if (!container) return;

          // Remove any empty rich-item shells left behind after ad inner content was stripped
          container.querySelectorAll('ytd-rich-item-renderer').forEach((item) => {{
            const content = item.querySelector(':scope > #content');
            if (!content || content.children.length === 0) {{
              item.remove();
            }}
          }});

          const directRows = Array.from(container.children).filter(
            (ch) => ch.tagName === 'YTD-RICH-GRID-ROW'
          );
          if (!directRows.length) return;

          const cssPerRow = parseInt(
            getComputedStyle(grid).getPropertyValue('--ytd-rich-grid-items-per-row'),
            10
          );
          let targetPerRow = Number.isFinite(cssPerRow) && cssPerRow >= 1 && cssPerRow <= 8 ? cssPerRow : 0;
          if (!targetPerRow) {{
            for (const row of directRows) {{
              const rc = row.querySelector(':scope > #contents');
              if (rc) targetPerRow = Math.max(targetPerRow, rc.querySelectorAll(':scope > ytd-rich-item-renderer').length);
            }}
          }}
          if (!targetPerRow || targetPerRow < 2) return;

          // Walk contiguous runs of ytd-rich-grid-row (stopping at section shelves like Shorts)
          const children = Array.from(container.children);
          let idx = 0;
          while (idx < children.length) {{
            if (children[idx].tagName !== 'YTD-RICH-GRID-ROW') {{
              idx++;
              continue;
            }}
            const run = [];
            while (idx < children.length && children[idx].tagName === 'YTD-RICH-GRID-ROW') {{
              run.push(children[idx]);
              idx++;
            }}
            if (run.length < 2) continue;

            for (let r = 0; r < run.length; r++) {{
              const curContents = run[r].querySelector(':scope > #contents');
              if (!curContents) continue;
              let curItems = curContents.querySelectorAll(':scope > ytd-rich-item-renderer');
              let donor = r + 1;
              while (curItems.length < targetPerRow && donor < run.length) {{
                const nextContents = run[donor].querySelector(':scope > #contents');
                const nextFirst = nextContents && nextContents.querySelector(':scope > ytd-rich-item-renderer');
                if (nextFirst) {{
                  curContents.appendChild(nextFirst);
                  curItems = curContents.querySelectorAll(':scope > ytd-rich-item-renderer');
                }} else {{
                  donor++;
                }}
              }}
            }}

            // Remove any trailing grid rows that became completely empty
            for (const row of run) {{
              const rc = row.querySelector(':scope > #contents');
              if (rc && rc.children.length === 0) {{
                row.remove();
              }}
            }}
          }}
        }});
      }} catch (_) {{}}
    }};

    const purgeYtAdNodes = () => {{
      ensureStyle();
      let hits = 0;
      let removedAnyGridCell = false;
      try {{
        let countedShellIds = window.__veloCountedAdShells || (window.__veloCountedAdShells = new Set());
        document.querySelectorAll(YT_AD_NODE_SEL).forEach((el) => {{
          const cell = el.closest(
            'ytd-rich-item-renderer, ytd-rich-section-renderer, ytd-video-renderer, ytd-item-section-renderer'
          );
          const target =
            cell && cell.tagName === 'YTD-ITEM-SECTION-RENDERER'
              ? (cell.querySelectorAll('ytd-video-renderer, ytd-channel-renderer, ytd-playlist-renderer').length === 0 ? cell : el)
              : (cell || el);
          const isStaticShell = target.id === 'player-ads' || target.id === 'masthead-ad';
          const hasContent = target.childElementCount > 0 || (target.textContent || '').trim().length > 0;
          if (!countedNodes.has(target)) {{
            countedNodes.add(target);
            if (isStaticShell) {{
              if (hasContent && !countedShellIds.has(target.id)) {{
                countedShellIds.add(target.id);
                hits++;
              }}
            }} else if (hasContent) {{
              hits++;
            }}
          }}
          if (target.tagName === 'YTD-RICH-ITEM-RENDERER' || target.tagName === 'YTD-RICH-SECTION-RENDERER') {{
            removedAnyGridCell = true;
          }}
          target.remove();
        }});

        // Catch new Sponsored ViewModel cards that don't use ytd-ad-slot-renderer tags
        document.querySelectorAll('ytd-rich-item-renderer').forEach((item) => {{
          if (countedNodes.has(item)) return;
          const spBadge = item.querySelector('[aria-label="Sponsored"], .badge-style-type-ad, yt-ad-badge-view-model');
          if (spBadge) {{
            countedNodes.add(item);
            hits++;
            removedAnyGridCell = true;
            item.remove();
            return;
          }}
          const badgeShapes = item.querySelectorAll('badge-shape');
          for (const b of badgeShapes) {{
            if ((b.textContent || '').trim() === 'Sponsored') {{
              countedNodes.add(item);
              hits++;
              removedAnyGridCell = true;
              item.remove();
              return;
            }}
          }}
        }});

        if (removedAnyGridCell || document.querySelector('ytd-rich-grid-row')) {{
          rebalanceYtGridRows();
        }}

        document.querySelectorAll('tp-yt-paper-dialog').forEach((dlg) => {{
          if (dlg.querySelector('ytd-enforcement-message-view-model')) {{
            dlg.remove();
            const backdrop = document.querySelector('tp-yt-iron-overlay-backdrop');
            if (backdrop) backdrop.remove();
          }}
        }});

        const isAdPlaying = !!document.querySelector('.html5-video-player.ad-showing');
        if (isAdPlaying) {{
          const skip = document.querySelector('.ytp-skip-ad-button, .ytp-ad-skip-button, .ytp-ad-skip-button-modern');
          if (skip && skip.offsetParent !== null) {{
            skip.click();
            if (!countedNodes.has(skip)) {{
              countedNodes.add(skip);
              hits++;
            }}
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
      window.addEventListener('resize', schedulePurge);
      setInterval(() => {{
        if (!document.querySelector('.html5-video-player.ad-showing')) return;
        const skip = document.querySelector('.ytp-skip-ad-button, .ytp-ad-skip-button, .ytp-ad-skip-button-modern');
        if (skip && skip.offsetParent !== null) {{
          skip.click();
          if (!countedNodes.has(skip)) {{
            countedNodes.add(skip);
            reportBlocked(1);
          }}
        }}
        const adPlayer = document.querySelector('.ad-showing video');
        if (adPlayer && isFinite(adPlayer.duration) && adPlayer.duration > 0) {{
          adPlayer.muted = true;
          adPlayer.currentTime = adPlayer.duration;
        }}
      }}, 400);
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
            tok = tok_clean,
            src = src_tag,
            css = css_json
        )
    }

    pub fn cosmetic_injection_script(&self) -> String {
        Self::document_start_adblock_script(2, "shield", "testtok")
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

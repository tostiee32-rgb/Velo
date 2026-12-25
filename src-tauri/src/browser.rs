use crate::flow::FlowManager;
use crate::models::{
    BrowserSettings, BrowserStateSnapshot, ClosedTab, DownloadItem, LayoutInsets, SavedSession,
    SavedTab, SystemStats, TabGroup, TabInfo, UblockPopupState,
};
use crate::omnibox;
use crate::shield::extract_host;
use crate::storage::Storage;
use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use tauri::webview::{DownloadEvent, NewWindowResponse, PageLoadEvent, WebviewBuilder};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder, WindowBuilder, WindowEvent};
use url::Url;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct PageContextMenuData {
    pub tab_id: String,
    pub selection: String,
    pub link_url: String,
    pub page_title: String,
    pub page_url: String,
    pub client_x: f64,
    pub client_y: f64,
}

pub fn generate_bridge_token() -> String {
    use rand::RngCore;
    let mut bytes = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let mut out = String::with_capacity(32);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{:02x}", b);
    }
    out
}

/// Unconditional navigation & popup safety allowlist for external webview tabs.
/// Prevents external websites from navigating or opening popups to Tauri internal
/// origins, local `file://` paths, `javascript:`, `data:`, or OS exploit protocol
/// handlers even if Safe Browsing is disabled.
pub fn is_allowed_web_navigation_url(raw_url: &str) -> bool {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.eq_ignore_ascii_case("about:blank") {
        return true;
    }
    let Ok(parsed) = Url::parse(trimmed) else {
        return false;
    };
    match parsed.scheme() {
        "http" | "https" => {
            if let Some(host) = parsed.host_str() {
                let h = host.to_ascii_lowercase();
                if h == "tauri.localhost" || h.ends_with(".tauri.localhost") {
                    return false;
                }
            } else {
                return false;
            }
            true
        }
        "chrome-extension" => {
            if let Some(host) = parsed.host_str() {
                host.len() == 32 && host.bytes().all(|b| b.is_ascii_lowercase())
            } else {
                false
            }
        }
        _ => false,
    }
}

pub fn is_chrome_web_store_url(raw_url: &str) -> bool {
    let Ok(parsed) = Url::parse(raw_url.trim()) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let h = host.to_ascii_lowercase();
    h == "chromewebstore.google.com"
        || (h == "chrome.google.com" && parsed.path().to_ascii_lowercase().starts_with("/webstore"))
}

fn build_page_bridge_init_script(token: &str) -> String {
    let tok: String = token
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(32)
        .collect();
    format!(
        r#"(function(){{
  if (window.__lumaPageBridgeReady) return;
  window.__lumaPageBridgeReady = true;
  const SIG_PREFIX = '__LUMA_SIG_{tok}__';

  function sendTitleSignal(kind, payload) {{
    try {{
      const orig = document.title;
      document.title = SIG_PREFIX + kind + '__' + payload;
      setTimeout(() => {{ try {{ document.title = orig; }} catch(_) {{}} }}, 12);
    }} catch(_) {{}}
  }}

  // 1. Luma floating right-click menu (requires genuine user gesture e.isTrusted)
  //    Uses bubble phase & respects e.defaultPrevented so site menus (YouTube player,
  //    Discord, Google Docs, etc.) work natively. Hold Shift + Right-Click for WebView2's menu.
  window.addEventListener('contextmenu', function(e) {{
    if (!e.isTrusted || e.shiftKey || e.defaultPrevented) return;
    const t = e.target;
    const sel = (window.getSelection && String(window.getSelection()).trim()) || '';
    const isEditable = !!(t && (t.isContentEditable || /^(INPUT|TEXTAREA)$/i.test(t.tagName || '')));
    if (isEditable && !sel) return;
    const anchor = t && t.closest ? t.closest('a[href]') : null;
    e.preventDefault();
    const payload = JSON.stringify({{
      selection: sel.slice(0, 3000),
      linkUrl: anchor ? String(anchor.href || '') : '',
      pageTitle: String(document.title || ''),
      clientX: Math.round(e.clientX || 0),
      clientY: Math.round(e.clientY || 0)
    }});
    sendTitleSignal('RCLICK', payload);
  }}, false);

  // 2. Chrome Web Store: relabel "Add to Chrome" -> "Add to Luma" and intercept genuine user clicks
  const host = (location.hostname || '').toLowerCase();
  if (location.protocol === 'https:' && (host === 'chromewebstore.google.com' || (host === 'chrome.google.com' && location.pathname.toLowerCase().startsWith('/webstore')))) {{
    const extractId = () => {{
      const m = location.pathname.match(/\/([a-p]{{32}})(?:\/|$)/i);
      return m ? m[1].toLowerCase() : null;
    }};
    const isInstallBtn = (el) => {{
      if (!el) return false;
      const txt = (el.innerText || el.textContent || '').trim().toLowerCase();
      return txt === 'add to chrome' || txt === 'add to luma' || txt === 'get' || txt === 'install';
    }};
    const relabelButtons = () => {{
      if (!extractId()) return;
      document.querySelectorAll('button, [role="button"]').forEach((btn) => {{
        const txt = (btn.innerText || btn.textContent || '').trim();
        if (/^add to chrome$/i.test(txt)) {{
          const walker = document.createTreeWalker(btn, NodeFilter.SHOW_TEXT);
          let node;
          while ((node = walker.nextNode())) {{
            if (/add to chrome/i.test(node.nodeValue || '')) {{
              node.nodeValue = node.nodeValue.replace(/add to chrome/gi, 'Add to Luma');
            }}
          }}
          btn.dataset.lumaInstallBtn = '1';
        }}
      }});
    }};
    const obs = new MutationObserver(relabelButtons);
    if (document.documentElement) {{
      obs.observe(document.documentElement, {{ childList: true, subtree: true }});
    }}
    window.addEventListener('DOMContentLoaded', relabelButtons);
    setTimeout(relabelButtons, 800);

    window.addEventListener('click', function(e) {{
      if (!e.isTrusted) return;
      const id = extractId();
      if (!id) return;
      const btn = e.target && e.target.closest ? e.target.closest('button, [role="button"]') : null;
      if (!btn) return;
      if (btn.dataset.lumaInstallBtn === '1' || isInstallBtn(btn)) {{
        e.preventDefault();
        e.stopPropagation();
        e.stopImmediatePropagation();
        btn.dataset.lumaInstallBtn = '1';
        sendTitleSignal('EXT_INSTALL', id);
      }}
    }}, true);
  }}

  // 3. Capture the site's exact rendered favicon (matches Chrome, including dark-mode & local/VPN-only sites)
  const reportSiteFavicon = () => {{
    try {{
      if (location.protocol !== 'https:' && location.protocol !== 'http:') return;
      const curH = (location.hostname || '').toLowerCase().replace(/^www\./, '');
      if (
        curH === 'github.com' ||
        curH === 'youtube.com' ||
        curH === 'gmail.com' ||
        curH === 'mail.google.com' ||
        curH === 'google.com' ||
        curH === 'hyperbeam.com' ||
        curH.endsWith('.hyperbeam.com') ||
        curH === 'gemini.google.com'
      ) return;
      const links = Array.from(document.querySelectorAll('link[rel*="icon" i][href]'));
      if (!links.length) return;
      const scoreLink = (el) => {{
        const rel = (el.getAttribute('rel') || '').toLowerCase();
        const href = (el.getAttribute('href') || '').toLowerCase();
        const type = (el.getAttribute('type') || '').toLowerCase();
        let sc = 10;
        if (rel.includes('apple-touch-icon')) sc += 4;
        if (rel === 'icon' || rel === 'shortcut icon') sc += 45;
        if (href.includes('dark') || (el.getAttribute('media') || '').includes('dark')) sc += 30;
        if (type.includes('svg') || href.endsWith('.svg')) sc += 34;
        else if (type.includes('png') || href.endsWith('.png')) sc += 22;
        else if (href.endsWith('.ico')) sc += 6;
        const szAttr = (el.getAttribute('sizes') || '').toLowerCase();
        let maxSz = 0;
        if (szAttr.includes('any')) maxSz = 256;
        else {{
          for (const m of szAttr.matchAll(/(\d+)x\d+/g)) {{
            maxSz = Math.max(maxSz, parseInt(m[1], 10) || 0);
          }}
        }}
        if (maxSz >= 128) sc += 44;
        else if (maxSz >= 96) sc += 38;
        else if (maxSz >= 64) sc += 28;
        else if (maxSz >= 48) sc += 18;
        else if (maxSz > 0 && maxSz <= 32) sc -= 10;
        if (href.includes('144x144') || href.includes('192x192') || href.includes('128x128')) sc += 24;
        else if (href.includes('32x32') || href.includes('16x16')) sc -= 12;
        if (rel.includes('mask-icon')) sc -= 100;
        return sc;
      }};
      links.sort((a, b) => scoreLink(b) - scoreLink(a));
      const best = links[0];
      if (!best) return;
      const absUrl = new URL(best.getAttribute('href'), location.href).href;
      if (!/^https?:\/\//i.test(absUrl)) return;
      sendTitleSignal('FAVICON', absUrl.slice(0, 512));
    }} catch (_) {{}}
  }};
  if (document.readyState === 'loading') {{
    document.addEventListener('DOMContentLoaded', () => setTimeout(reportSiteFavicon, 350), {{ once: true }});
  }} else {{
    setTimeout(reportSiteFavicon, 350);
  }}

  // 4. Auto-detect signed-in Google account & real profile picture on *.google.com / *.youtube.com
  if (location.protocol === 'https:' && (/(^|\.)google\.com$/.test(host) || /(^|\.)youtube\.com$/.test(host))) {{
    let lastSentGa = '';
    let gaTimer = null;
    const gHost1 = '.' + 'google' + 'usercontent.com';
    const gHost2 = '.' + 'gg' + 'pht.com';
    const isGoogleAvatarSrc = (src) => {{
      const u = String(src || '');
      if (!u.startsWith('https://')) return false;
      try {{
        const p = new URL(u);
        const h = p.hostname.toLowerCase();
        if (h.endsWith(gHost1)) {{
          return p.pathname.startsWith('/ogw/') || p.pathname.startsWith('/a/') || p.pathname.startsWith('/a-/');
        }}
        if (h.endsWith(gHost2)) return true;
      }} catch (_) {{}}
      return false;
    }};
    const scanGoogleProfile = () => {{
      try {{
        let name = '';
        let email = '';
        let avatarUrl = '';
        const candidates = document.querySelectorAll(
          'a[aria-label*="Google Account"], button[aria-label*="Google Account"], a[href*="SignOutOptions"], a[aria-label*="@"], button[aria-label*="@"], [data-email*="@"]'
        );
        for (const el of candidates) {{
          const lbl = String(el.getAttribute('aria-label') || el.getAttribute('data-email') || el.getAttribute('title') || '').trim();
          const emailMatch = lbl.match(/[a-zA-Z0-9._%+\-]+@[a-zA-Z0-9.\-]+\.[a-zA-Z]{{2,}}/);
          if (emailMatch) {{
            email = emailMatch[0].toLowerCase();
            const cleaned = lbl
              .replace(/^Google Account\s*:\s*/i, '')
              .replace(emailMatch[0], '')
              .replace(/[()\n\r]+/g, ' ')
              .trim();
            if (cleaned) name = cleaned;
            const img = el.querySelector('img[src]');
            if (img && isGoogleAvatarSrc(img.src)) avatarUrl = String(img.src);
            break;
          }}
        }}
        if (!avatarUrl) {{
          const avSelectors = [
            'a[href*="SignOutOptions"] img[src]',
            'a[aria-label*="Google Account"] img[src]',
            'button[aria-label*="Google Account"] img[src]',
            'button#avatar-btn img[src]',
            'ytd-topbar-menu-button-renderer img#img[src]',
            'img[src*="googleusercontent"]'
          ];
          for (const sel of avSelectors) {{
            const im = document.querySelector(sel);
            if (im && isGoogleAvatarSrc(im.src)) {{
              avatarUrl = String(im.src);
              if (!name) {{
                const alt = String(im.getAttribute('alt') || '').trim();
                if (alt && !/^avatar|profile|google/i.test(alt)) name = alt;
              }}
              break;
            }}
          }}
        }}
        if (email || avatarUrl) {{
          const sig = email + '|' + name + '|' + avatarUrl;
          if (sig !== lastSentGa) {{
            lastSentGa = sig;
            sendTitleSignal('GACCOUNT', JSON.stringify({{
              email: email.slice(0, 180),
              name: name.slice(0, 80),
              avatarUrl: avatarUrl.slice(0, 512)
            }}));
          }}
          if (email && avatarUrl && gaObs) {{
            try {{ gaObs.disconnect(); }} catch (_) {{}}
          }}
        }}
      }} catch (_) {{}}
    }};
    const scheduleGaScan = () => {{
      if (gaTimer) return;
      gaTimer = setTimeout(() => {{
        gaTimer = null;
        scanGoogleProfile();
      }}, 500);
    }};
    let gaObs = null;
    try {{
      gaObs = new MutationObserver(scheduleGaScan);
      if (document.documentElement) {{
        gaObs.observe(document.documentElement, {{ childList: true, subtree: true }});
      }}
    }} catch (_) {{}}
    setTimeout(scanGoogleProfile, 700);
    setTimeout(scanGoogleProfile, 2200);
    setTimeout(scanGoogleProfile, 4500);
    window.addEventListener('load', () => setTimeout(scanGoogleProfile, 500), {{ once: true }});
  }}

  // 5. Chrome-parity scroll preservation across page reloads (prevents WebView2 jumping to top on F5 / Reload)
  try {{
    const SCROLL_KEY = '__luma_reload_scroll_v1';
    const saveScrollNow = () => {{
      try {{
        if (location.protocol !== 'https:' && location.protocol !== 'http:') return;
        const sx = Math.round(window.scrollX || window.pageXOffset || 0);
        const sy = Math.round(window.scrollY || window.pageYOffset || 0);
        sessionStorage.setItem(SCROLL_KEY, JSON.stringify({{
          href: location.href,
          x: sx,
          y: sy,
          ts: Date.now()
        }}));
      }} catch (_) {{}}
    }};
    window.__lumaSaveScrollForReload = saveScrollNow;
    window.addEventListener('beforeunload', saveScrollNow);
    window.addEventListener('pagehide', saveScrollNow);

    const rawSaved = sessionStorage.getItem(SCROLL_KEY);
    if (rawSaved) {{
      let navType = '';
      try {{
        const navs = performance.getEntriesByType && performance.getEntriesByType('navigation');
        if (navs && navs[0] && navs[0].type) navType = String(navs[0].type);
      }} catch (_) {{}}
      const parsed = JSON.parse(rawSaved);
      const isFresh = parsed && parsed.href === location.href && (Date.now() - (parsed.ts || 0)) < 15000;
      const targetY = Number(parsed && parsed.y) || 0;
      const targetX = Number(parsed && parsed.x) || 0;
      if (isFresh && (navType === 'reload' || navType === '') && (targetY > 0 || targetX > 0)) {{
        sessionStorage.removeItem(SCROLL_KEY);
        let userInteracted = false;
        let stopped = false;
        const stopRestore = () => {{
          userInteracted = true;
          stopped = true;
          try {{ if (rObs) rObs.disconnect(); }} catch (_) {{}}
          try {{ if (mObs) mObs.disconnect(); }} catch (_) {{}}
        }};
        window.addEventListener('wheel', stopRestore, {{ passive: true, once: true }});
        window.addEventListener('touchstart', stopRestore, {{ passive: true, once: true }});
        window.addEventListener('pointerdown', stopRestore, {{ passive: true, once: true }});
        window.addEventListener('keydown', (e) => {{
          if (['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown', 'Home', 'End', ' '].includes(e.key)) stopRestore();
        }}, {{ passive: true }});

        let rObs = null;
        let mObs = null;
        const tryRestore = () => {{
          if (stopped || userInteracted) return;
          const docEl = document.documentElement;
          if (!docEl) return;
          const maxScroll = Math.max(0, (docEl.scrollHeight || 0) - (window.innerHeight || 0));
          const curY = window.scrollY || window.pageYOffset || 0;
          if (Math.abs(curY - targetY) <= 4 && Math.abs((window.scrollX || 0) - targetX) <= 4) {{
            return;
          }}
          if (maxScroll >= Math.min(targetY, 40) || document.readyState === 'complete') {{
            try {{
              window.scrollTo({{ left: targetX, top: Math.min(targetY, maxScroll), behavior: 'instant' }});
            }} catch (_) {{
              window.scrollTo(targetX, Math.min(targetY, maxScroll));
            }}
          }}
        }};

        const startRestoring = () => {{
          if (stopped) return;
          tryRestore();
          requestAnimationFrame(tryRestore);
          setTimeout(tryRestore, 80);
          setTimeout(tryRestore, 220);
          setTimeout(tryRestore, 500);
          try {{
            if (typeof ResizeObserver !== 'undefined' && document.documentElement) {{
              rObs = new ResizeObserver(tryRestore);
              rObs.observe(document.documentElement);
            }}
          }} catch (_) {{}}
          try {{
            if (document.body) {{
              mObs = new MutationObserver(tryRestore);
              mObs.observe(document.body, {{ childList: true, subtree: true }});
            }}
          }} catch (_) {{}}
          setTimeout(() => {{
            stopped = true;
            try {{ if (rObs) rObs.disconnect(); }} catch (_) {{}}
            try {{ if (mObs) mObs.disconnect(); }} catch (_) {{}}
          }}, 1800);
        }};

        if (document.readyState === 'loading') {{
          document.addEventListener('DOMContentLoaded', startRestoring, {{ once: true }});
        }} else {{
          startRestoring();
        }}
        window.addEventListener('load', tryRestore, {{ once: true }});
      }} else if (!isFresh) {{
        sessionStorage.removeItem(SCROLL_KEY);
      }}
    }}
  }} catch (_) {{}}

  // 6. HTML5 Fullscreen sync (ensures Luma top bar hides cleanly on YouTube/video fullscreen)
  try {{
    let lastFsState = null;
    const reportFullscreen = () => {{
      try {{
        const isFs = !!(document.fullscreenElement || document.webkitFullscreenElement);
        if (isFs === lastFsState) return;
        lastFsState = isFs;
        sendTitleSignal('FULLSCREEN', isFs ? '1' : '0');
      }} catch (_) {{}}
    }};
    document.addEventListener('fullscreenchange', reportFullscreen, true);
    document.addEventListener('webkitfullscreenchange', reportFullscreen, true);
  }} catch (_) {{}}

  // 7. General credential capture for traditional, multi-step, Shadow DOM, and SPA (fetch/XHR) logins
  try {{
    const isSecureForCreds =
      location.protocol === 'https:' ||
      (location.protocol === 'http:' && (host === 'localhost' || host === '127.0.0.1'));
    if (isSecureForCreds && window.top === window) {{
      const USER_KEY = '__luma_pending_user_v1';
      let lastPassword = '';
      let lastPasswordAt = 0;
      let lastCapturedSig = '';
      let captureTimer = null;

      const collectAllInputs = (root, out, seen) => {{
        if (!root || seen.has(root)) return;
        seen.add(root);
        try {{
          const nodes = root.querySelectorAll ? root.querySelectorAll('*') : [];
          for (const node of nodes) {{
            if (node.tagName === 'INPUT') out.push(node);
            if (node.shadowRoot) collectAllInputs(node.shadowRoot, out, seen);
          }}
        }} catch (_) {{}}
      }};

      const looksLikeUsernameInput = (el) => {{
        if (!el || el.tagName !== 'INPUT') return false;
        const t = (el.type || 'text').toLowerCase();
        if (!['text', 'email', 'tel', ''].includes(t)) return false;
        const ac = (el.getAttribute('autocomplete') || '').toLowerCase();
        if (ac.includes('username') || ac.includes('email')) return true;
        if (t === 'email') return true;
        const meta = [
          el.name,
          el.id,
          el.placeholder,
          el.getAttribute('aria-label'),
          el.getAttribute('data-testid')
        ].join(' ').toLowerCase();
        return /(email|e-mail|user|login|account|identifier|phone)/.test(meta);
      }};

      const rememberUsername = (val) => {{
        const v = String(val || '').trim();
        if (!v || v.length > 256) return;
        try {{
          sessionStorage.setItem(USER_KEY, JSON.stringify({{ u: v, ts: Date.now() }}));
        }} catch (_) {{}}
      }};

      const getRememberedUsername = () => {{
        try {{
          const raw = sessionStorage.getItem(USER_KEY);
          if (!raw) return '';
          const p = JSON.parse(raw);
          if (p && p.u && (Date.now() - (p.ts || 0)) < 600000) return String(p.u);
        }} catch (_) {{}}
        return '';
      }};

      const findCurrentCredentials = () => {{
        const inputs = [];
        collectAllInputs(document, inputs, new Set());
        let passVal = '';
        let passEl = null;
        for (const inp of inputs) {{
          if ((inp.type || '').toLowerCase() === 'password' && inp.value && inp.value.length >= 2) {{
            passVal = inp.value;
            passEl = inp;
            break;
          }}
        }}
        if (!passVal && lastPassword && (Date.now() - lastPasswordAt) < 120000) {{
          passVal = lastPassword;
        }}
        if (!passVal) return null;

        let userVal = '';
        const scope = (passEl && passEl.form)
          ? inputs.filter((i) => i.form === passEl.form && i !== passEl)
          : inputs.filter((i) => i !== passEl);
        for (const inp of scope) {{
          if (looksLikeUsernameInput(inp) && inp.value && inp.value.trim()) {{
            userVal = inp.value.trim();
            break;
          }}
        }}
        if (!userVal) {{
          for (const inp of inputs) {{
            if (inp !== passEl && looksLikeUsernameInput(inp) && inp.value && inp.value.trim()) {{
              userVal = inp.value.trim();
              break;
            }}
          }}
        }}
        if (!userVal && passEl) {{
          const idx = inputs.indexOf(passEl);
          for (let i = idx - 1; i >= 0; i--) {{
            const t = (inputs[i].type || 'text').toLowerCase();
            if ((t === 'text' || t === 'email' || t === 'tel') && inputs[i].value && inputs[i].value.trim()) {{
              userVal = inputs[i].value.trim();
              break;
            }}
          }}
        }}
        if (!userVal) userVal = getRememberedUsername();
        return {{ username: userVal.slice(0, 256), password: passVal.slice(0, 512) }};
      }};

      const emitCapture = (delayMs) => {{
        clearTimeout(captureTimer);
        const run = () => {{
          const creds = findCurrentCredentials();
          if (!creds || !creds.password) return;
          const sig = location.origin + '|' + creds.username + '|' + creds.password;
          if (sig === lastCapturedSig) return;
          lastCapturedSig = sig;
          sendTitleSignal('CRED_CAPTURE', JSON.stringify({{
            url: location.href.slice(0, 512),
            username: creds.username,
            password: creds.password
          }}));
        }};
        if (delayMs > 0) captureTimer = setTimeout(run, delayMs);
        else run();
      }};

      const onInputTrack = (e) => {{
        const path = e.composedPath ? e.composedPath() : [e.target];
        const el = path[0];
        if (!el || el.tagName !== 'INPUT') return;
        const t = (el.type || 'text').toLowerCase();
        if (t === 'password') {{
          if (el.value) {{
            lastPassword = el.value;
            lastPasswordAt = Date.now();
          }}
        }} else if (looksLikeUsernameInput(el) && el.value) {{
          rememberUsername(el.value);
        }}
      }};
      document.addEventListener('input', onInputTrack, true);
      document.addEventListener('change', onInputTrack, true);

      document.addEventListener('submit', () => emitCapture(0), true);
      document.addEventListener('keydown', (e) => {{
        if (e.key !== 'Enter') return;
        const path = e.composedPath ? e.composedPath() : [e.target];
        const el = path[0];
        if (el && el.tagName === 'INPUT' && (el.type || '').toLowerCase() === 'password' && el.value) {{
          lastPassword = el.value;
          lastPasswordAt = Date.now();
          emitCapture(120);
        }}
      }}, true);

      document.addEventListener('click', (e) => {{
        if (!e.isTrusted) return;
        const path = e.composedPath ? e.composedPath() : [e.target];
        const btn = path.find((n) => n && n.tagName && (n.tagName === 'BUTTON' || (n.tagName === 'INPUT' && n.type === 'submit') || (n.getAttribute && n.getAttribute('role') === 'button')));
        if (!btn) return;
        const txt = String(btn.innerText || btn.textContent || btn.value || '').trim().toLowerCase();
        const isSubmitLike = btn.type === 'submit' || /(sign in|log in|login|continue|next|submit|confirm|enter)/.test(txt);
        if (isSubmitLike && (lastPassword || document.querySelector('input[type="password"]'))) {{
          emitCapture(220);
        }}
      }}, true);

      const hookHistory = (fnName) => {{
        const orig = history[fnName];
        if (typeof orig !== 'function') return;
        history[fnName] = function() {{
          if (lastPassword && (Date.now() - lastPasswordAt) < 120000) {{
            emitCapture(0);
          }}
          return orig.apply(this, arguments);
        }};
      }};
      hookHistory('pushState');
      hookHistory('replaceState');
      window.addEventListener('pagehide', () => {{
        if (lastPassword && (Date.now() - lastPasswordAt) < 120000) emitCapture(0);
      }});
    }}
  }} catch (_) {{}}
}})();"#,
        tok = tok
    )
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveDownloadInfo {
    pub id: String,
    pub filename: String,
    pub url: String,
    pub path: String,
    pub received_bytes: u64,
    pub total_bytes: u64,
    pub started_at: i64,
    pub incognito: bool,
}

#[derive(Debug, Clone)]
pub struct TabHistoryEntry {
    pub url: String,
    /// Generation ID of the WebView2 instance that visited this entry (`0` for internal `luma://` pages).
    pub wv_gen: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingReloadAttempt {
    pub attempt_id: u64,
    pub wv_gen: u64,
    pub progress_seen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReloadAction {
    /// Issue an in-place WebView2 reload and monitor it with a watchdog for `attempt_id`.
    ReloadWithWatchdog { attempt_id: u64 },
    /// Immediately tear down and recreate the tab's WebView2 at its current URL.
    RecreateImmediately,
}

/// Tracks per-tab reload watchdogs and background GPU-reset repaint flags so dead,
/// suspended, or silently-frozen WebView2 controllers always recover reliably.
#[derive(Debug, Default)]
pub struct TabLifecycleTracker {
    next_attempt_id: u64,
    pending_reloads: HashMap<String, PendingReloadAttempt>,
    needs_repaint_after_gpu_reset: HashSet<String>,
}

impl TabLifecycleTracker {
    pub fn plan_reload(
        &mut self,
        tab_id: &str,
        wv_gen: Option<u64>,
        is_crashed: bool,
        is_sleeping: bool,
        has_live_webview: bool,
    ) -> ReloadAction {
        let Some(gen) = wv_gen else {
            self.pending_reloads.remove(tab_id);
            return ReloadAction::RecreateImmediately;
        };
        if is_crashed || is_sleeping || !has_live_webview {
            self.pending_reloads.remove(tab_id);
            return ReloadAction::RecreateImmediately;
        }
        // If a previous reload on the exact same WebView generation never even started loading,
        // pressing Refresh again escalates immediately to a full WebView recreation.
        if let Some(existing) = self.pending_reloads.get(tab_id) {
            if existing.wv_gen == gen && !existing.progress_seen {
                self.pending_reloads.remove(tab_id);
                return ReloadAction::RecreateImmediately;
            }
        }
        self.next_attempt_id = self.next_attempt_id.wrapping_add(1).max(1);
        let attempt_id = self.next_attempt_id;
        self.pending_reloads.insert(
            tab_id.to_string(),
            PendingReloadAttempt {
                attempt_id,
                wv_gen: gen,
                progress_seen: false,
            },
        );
        ReloadAction::ReloadWithWatchdog { attempt_id }
    }

    pub fn mark_load_progress(&mut self, tab_id: &str, wv_gen: u64) {
        if let Some(entry) = self.pending_reloads.get_mut(tab_id) {
            if entry.wv_gen == wv_gen {
                entry.progress_seen = true;
            }
        }
    }

    pub fn mark_load_finished(&mut self, tab_id: &str, wv_gen: u64) {
        if self
            .pending_reloads
            .get(tab_id)
            .map(|e| e.wv_gen == wv_gen)
            .unwrap_or(false)
        {
            self.pending_reloads.remove(tab_id);
        }
    }

    pub fn cancel_reload(&mut self, tab_id: &str) {
        self.pending_reloads.remove(tab_id);
    }

    pub fn should_recover_on_watchdog(
        &mut self,
        tab_id: &str,
        attempt_id: u64,
        current_wv_gen: Option<u64>,
        is_still_loading: bool,
        tab_exists: bool,
    ) -> bool {
        let Some(entry) = self.pending_reloads.get(tab_id) else {
            return false;
        };
        if entry.attempt_id != attempt_id {
            return false;
        }
        let entry = self.pending_reloads.remove(tab_id).unwrap();
        if !tab_exists || !is_still_loading || current_wv_gen != Some(entry.wv_gen) {
            return false;
        }
        !entry.progress_seen
    }

    pub fn mark_gpu_reset_for_background_tabs(
        &mut self,
        live_tab_ids: &[String],
        active_tab_id: Option<&str>,
    ) {
        for tid in live_tab_ids {
            if active_tab_id != Some(tid.as_str()) {
                self.needs_repaint_after_gpu_reset.insert(tid.clone());
            }
        }
    }

    pub fn take_needs_gpu_repaint(&mut self, tab_id: &str) -> bool {
        self.needs_repaint_after_gpu_reset.remove(tab_id)
    }

    pub fn remove_tab(&mut self, tab_id: &str) {
        self.pending_reloads.remove(tab_id);
        self.needs_repaint_after_gpu_reset.remove(tab_id);
    }
}

pub struct AppState {
    pub storage: Arc<Storage>,
    pub flow: Arc<FlowManager>,
    pub settings: RwLock<BrowserSettings>,
    pub safe_browsing: RwLock<crate::safebrowsing::SafeBrowsingEngine>,
    pub tabs: RwLock<Vec<TabInfo>>,
    pub groups: RwLock<Vec<TabGroup>>,
    pub active_tab_id: RwLock<Option<String>>,
    pub closed_tabs: RwLock<Vec<ClosedTab>>,
    pub live_webviews: RwLock<HashSet<String>>,
    pub tab_history: RwLock<HashMap<String, (Vec<TabHistoryEntry>, usize)>>,
    pub history_nav_pending: RwLock<HashSet<String>>,
    pub next_wv_gen: AtomicU64,
    pub tab_wv_gen: RwLock<HashMap<String, u64>>,
    pub tab_native_history: RwLock<HashMap<String, (bool, bool)>>,
    pub crashed_tabs: RwLock<HashSet<String>>,
    pub last_tab_recovery: RwLock<HashMap<String, std::time::Instant>>,
    pub tab_lifecycle: RwLock<TabLifecycleTracker>,
    pub insets: RwLock<LayoutInsets>,
    pub total_blocked: AtomicU64,
    pub ext_total_blocked: AtomicU64,
    pub last_layout_rects: RwLock<HashMap<String, (i32, i32, i32, i32, bool)>>,
    pub last_block_emit_ms: AtomicU64,
    pub userscripts_cache: RwLock<Vec<crate::models::Userscript>>,
    pub pending_page_capture: RwLock<Option<(String, String, tokio::sync::oneshot::Sender<String>)>>,
    pub last_context_menu: RwLock<Option<PageContextMenuData>>,
    pub active_native_menu: RwLock<Option<String>>,
    pub last_menu_closed: RwLock<Option<(String, std::time::Instant)>>,
    pub active_popup_ext_id: RwLock<String>,
    pub current_menu_payload: RwLock<serde_json::Value>,
    pub current_menu_anchor: RwLock<(f64, f64, bool)>,
    pub gemini_open: AtomicBool,
    pub gemini_docked: AtomicBool,
    pub gemini_width: RwLock<f64>,
    pub tab_bridge_tokens: RwLock<HashMap<String, String>>,
    pub active_downloads: RwLock<HashMap<String, ActiveDownloadInfo>>,
    pub rescuing_downloads: RwLock<HashSet<String>>,
    pub bg_download_cancels: RwLock<HashMap<String, Arc<AtomicBool>>>,
    pub force_exiting: AtomicBool,
    pub search_bar_focused: AtomicBool,
    pub last_normal_window_bounds: RwLock<Option<crate::storage::SavedWindowBounds>>,
    pub native_ubol_webview_id: RwLock<Option<String>>,
    pub html_fullscreen_tab_id: RwLock<Option<String>>,
    pub html_fullscreen_prev_win_fs: AtomicBool,
}

impl AppState {
    pub fn new(storage: Arc<Storage>) -> Arc<Self> {
        let settings = storage.load_settings();
        let (threats, threat_ts) = storage.load_threat_domains();
        let safe_browsing = crate::safebrowsing::SafeBrowsingEngine::new(threats, threat_ts);
        let initial_userscripts = storage.get_userscripts().unwrap_or_default();
        let cached_ubol_id = std::fs::read_to_string(
            storage.data_dir.join("native-extensions").join("ubol_runtime_id.txt"),
        )
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_lowercase()));
        let flow = Arc::new(FlowManager::new(storage.clone(), &settings));

        Arc::new(Self {
            storage,
            flow,
            settings: RwLock::new(settings),
            safe_browsing: RwLock::new(safe_browsing),
            tabs: RwLock::new(Vec::new()),
            groups: RwLock::new(Vec::new()),
            active_tab_id: RwLock::new(None),
            closed_tabs: RwLock::new(Vec::new()),
            live_webviews: RwLock::new(HashSet::new()),
            tab_history: RwLock::new(HashMap::new()),
            history_nav_pending: RwLock::new(HashSet::new()),
            next_wv_gen: AtomicU64::new(1),
            tab_wv_gen: RwLock::new(HashMap::new()),
            tab_native_history: RwLock::new(HashMap::new()),
            crashed_tabs: RwLock::new(HashSet::new()),
            last_tab_recovery: RwLock::new(HashMap::new()),
            tab_lifecycle: RwLock::new(TabLifecycleTracker::default()),
            insets: RwLock::new(LayoutInsets {
                top: 112.0,
                ..Default::default()
            }),
            total_blocked: AtomicU64::new(0),
            ext_total_blocked: AtomicU64::new(0),
            last_layout_rects: RwLock::new(HashMap::new()),
            last_block_emit_ms: AtomicU64::new(0),
            userscripts_cache: RwLock::new(initial_userscripts),
            pending_page_capture: RwLock::new(None),
            last_context_menu: RwLock::new(None),
            active_native_menu: RwLock::new(None),
            last_menu_closed: RwLock::new(None),
            active_popup_ext_id: RwLock::new(String::new()),
            current_menu_payload: RwLock::new(serde_json::Value::Null),
            current_menu_anchor: RwLock::new((100.0, 80.0, true)),
            gemini_open: AtomicBool::new(false),
            gemini_docked: AtomicBool::new(false),
            gemini_width: RwLock::new(480.0),
            tab_bridge_tokens: RwLock::new(HashMap::new()),
            active_downloads: RwLock::new(HashMap::new()),
            rescuing_downloads: RwLock::new(HashSet::new()),
            bg_download_cancels: RwLock::new(HashMap::new()),
            force_exiting: AtomicBool::new(false),
            search_bar_focused: AtomicBool::new(false),
            last_normal_window_bounds: RwLock::new(None),
            native_ubol_webview_id: RwLock::new(cached_ubol_id),
            html_fullscreen_tab_id: RwLock::new(None),
            html_fullscreen_prev_win_fs: AtomicBool::new(false),
        })
    }

    pub fn snapshot(&self) -> BrowserStateSnapshot {
        let tabs = self.tabs.read().map(|g| g.clone()).unwrap_or_default();
        let active_tab_id = self.active_tab_id.read().map(|g| g.clone()).ok().flatten();
        let groups = self.groups.read().map(|g| g.clone()).unwrap_or_default();
        let closed_tabs_count = self.closed_tabs.read().map(|g| g.len()).unwrap_or(0);
        let active_webviews_count = self.live_webviews.read().map(|g| g.len()).unwrap_or(0);
        BrowserStateSnapshot {
            tabs,
            active_tab_id,
            groups,
            closed_tabs_count,
            total_blocked: self.total_blocked.load(Ordering::Relaxed),
            ext_total_blocked: self.ext_total_blocked.load(Ordering::Relaxed),
            active_webviews_count,
        }
    }

    pub fn emit_state(&self, app: &AppHandle) {
        let snap = self.snapshot();
        if let Some(win) = app.get_window("main") {
            let win_title = snap
                .active_tab_id
                .as_deref()
                .and_then(|aid| snap.tabs.iter().find(|t| t.id == aid))
                .map(|t| {
                    if t.title.is_empty() || t.title == "New Tab" {
                        "Luma".to_string()
                    } else {
                        format!("{} — Luma", t.title)
                    }
                })
                .unwrap_or_else(|| "Luma".to_string());
            let _ = win.set_title(&win_title);
        }
        let _ = app.emit_to("chrome", "browser:state", &snap);
    }

    pub fn active_adblock_extension(&self) -> Option<(String, String)> {
        let list = self.userscripts_cache.read().ok()?;
        list.iter()
            .find(|sc| {
                sc.enabled
                    && (sc.id.starts_with("ext-adblock-")
                        || sc.name.to_ascii_lowercase().contains("ublock"))
            })
            .map(|sc| (sc.id.clone(), sc.name.clone()))
    }

    pub fn refresh_userscripts_cache(&self) {
        if let Ok(list) = self.storage.get_userscripts() {
            if let Ok(mut guard) = self.userscripts_cache.write() {
                *guard = list;
            }
        }
    }

    pub fn emit_state_and_persist(&self, app: &AppHandle) {
        self.emit_state(app);
        self.persist_session();
    }

    fn build_saved_session(&self) -> SavedSession {
        let tabs = self.tabs.read().map(|g| g.clone()).unwrap_or_default();
        let active_id = self.active_tab_id.read().ok().and_then(|g| g.clone());
        let groups = self.groups.read().map(|g| g.clone()).unwrap_or_default();

        let saved_tabs: Vec<SavedTab> = tabs
            .iter()
            .filter(|t| !t.is_incognito && t.url != "luma://newtab")
            .map(|t| SavedTab {
                title: t.title.clone(),
                url: t.url.clone(),
                is_pinned: t.is_pinned,
                group_id: t.group_id.clone(),
            })
            .collect();

        let active_index = active_id
            .as_deref()
            .and_then(|aid| {
                tabs.iter()
                    .filter(|t| !t.is_incognito && t.url != "luma://newtab")
                    .position(|t| t.id == aid)
            })
            .unwrap_or(0);

        SavedSession {
            tabs: saved_tabs,
            active_index,
            groups,
        }
    }

    pub fn persist_session_sync(&self) {
        let mode = self
            .settings
            .read()
            .map(|g| g.startup_mode.clone())
            .unwrap_or_else(|_| "newtab".into());
        if mode != "restore" {
            let _ = self.storage.clear_session();
            return;
        }
        let session = self.build_saved_session();
        let _ = self.storage.save_session(&session);
    }

    pub fn persist_session(&self) {
        let mode = self
            .settings
            .read()
            .map(|g| g.startup_mode.clone())
            .unwrap_or_else(|_| "newtab".into());
        let storage = self.storage.clone();
        if mode != "restore" {
            tauri::async_runtime::spawn_blocking(move || {
                let _ = storage.clear_session();
            });
            return;
        }
        let session = self.build_saved_session();
        tauri::async_runtime::spawn_blocking(move || {
            let _ = storage.save_session(&session);
        });
    }

    pub fn system_stats(&self) -> SystemStats {
        let tabs = self.tabs.read().map(|g| g.clone()).unwrap_or_default();
        let sleeping = tabs.iter().filter(|t| t.is_sleeping).count();
        let active_webviews = self.live_webviews.read().map(|g| g.len()).unwrap_or(0);

        #[cfg(target_os = "windows")]
        let (platform, engine) = ("Windows", "WebView2 (Chromium / Blink)");
        #[cfg(target_os = "macos")]
        let (platform, engine) = ("macOS", "WKWebView (WebKit)");
        #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
        let (platform, engine) = ("Linux / ChromeOS", "WebKitGTK 4.1");

        SystemStats {
            version: env!("CARGO_PKG_VERSION").to_string(),
            platform: platform.into(),
            engine: engine.into(),
            active_webviews,
            sleeping_tabs: sleeping,
            total_tabs: tabs.len(),
            total_blocked: self.total_blocked.load(Ordering::Relaxed),
            data_dir: self.storage.data_dir.to_string_lossy().to_string(),
        }
    }
}

pub fn webview_label_for_tab_gen(tab_id: &str, wv_gen: u64) -> String {
    format!("tab-{}-g{}", tab_id, wv_gen)
}

pub fn current_webview_label_for_tab(state: &Arc<AppState>, tab_id: &str) -> Option<String> {
    state
        .tab_wv_gen
        .read()
        .ok()
        .and_then(|m| m.get(tab_id).copied())
        .map(|gen| webview_label_for_tab_gen(tab_id, gen))
}

pub fn get_tab_webview(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
) -> Option<tauri::Webview> {
    let label = current_webview_label_for_tab(state, tab_id)?;
    app.get_webview(&label)
}

fn is_current_tab_gen(state: &Arc<AppState>, tab_id: &str, wv_gen: u64) -> bool {
    state
        .tab_wv_gen
        .read()
        .ok()
        .and_then(|m| m.get(tab_id).copied())
        == Some(wv_gen)
}

fn close_tab_webview_instance(app: &AppHandle, state: &Arc<AppState>, tab_id: &str) {
    if let Some(label) = current_webview_label_for_tab(state, tab_id) {
        if let Some(wv) = app.get_webview(&label) {
            let _ = wv.hide();
            let _ = wv.close();
        }
        if let Ok(mut c) = state.last_layout_rects.write() {
            c.remove(&label);
        }
    }
    if let Ok(mut live) = state.live_webviews.write() {
        live.remove(tab_id);
    }
    if let Ok(mut toks) = state.tab_bridge_tokens.write() {
        toks.remove(tab_id);
    }
    if let Ok(mut crashed) = state.crashed_tabs.write() {
        crashed.remove(tab_id);
    }
    if let Ok(mut lc) = state.tab_lifecycle.write() {
        lc.cancel_reload(tab_id);
    }
    clear_tab_webview_history_state(state, tab_id);
}

pub fn window_scale_factor(win: &tauri::Window) -> f64 {
    win.current_monitor()
        .ok()
        .flatten()
        .map(|m| m.scale_factor())
        .filter(|s| s.is_finite() && *s > 0.25)
        .or_else(|| {
            win.scale_factor()
                .ok()
                .filter(|s| s.is_finite() && *s > 0.25)
        })
        .unwrap_or(1.0)
}

pub fn compute_content_physical_rect_with_right(
    app: &AppHandle,
    insets: LayoutInsets,
    extra_right: f64,
) -> Option<(i32, i32, u32, u32)> {
    let win = app.get_window("main")?;
    let scale = window_scale_factor(&win);
    let phys = win.inner_size().ok()?;

    let x = (insets.left.max(0.0).ceil() * scale).round() as i32;
    let y = (insets.top.max(0.0).ceil() * scale).round() as i32;
    let right_total = (insets.right.max(0.0).max(extra_right).ceil() * scale).round() as i32;
    let bottom = (insets.bottom.max(0.0).ceil() * scale).round() as i32;
    let w = (phys.width as i32 - x - right_total).max(1) as u32;
    let h = (phys.height as i32 - y - bottom).max(1) as u32;
    Some((x, y, w, h))
}

pub fn compute_content_physical_rect(
    app: &AppHandle,
    insets: LayoutInsets,
) -> Option<(i32, i32, u32, u32)> {
    compute_content_physical_rect_with_right(app, insets, 0.0)
}

fn apply_webview_rect_cached(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
    label: &str,
    wv: &tauri::Webview,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    visible: bool,
) {
    let key = (x, y, w as i32, h as i32, visible);
    if let Ok(cache) = state.last_layout_rects.read() {
        if cache.get(label) == Some(&key) {
            return;
        }
    }
    if visible {
        let show_ok = wv.show().is_ok();
        if !show_ok {
            if let Ok(mut cache) = state.last_layout_rects.write() {
                cache.remove(label);
            }
            let app_bg = app.clone();
            let state_bg = state.clone();
            let tid_bg = tab_id.to_string();
            tauri::async_runtime::spawn(async move {
                recover_dead_tab_webview(&app_bg, &state_bg, &tid_bg);
            });
            return;
        }
        let _ = wv.set_position(PhysicalPosition::new(x, y));
        let _ = wv.set_size(PhysicalSize::new(w, h));
        ensure_tab_webview_visible_on_top(app, state, tab_id, wv);
    } else {
        let _ = wv.hide();
    }
    if let Ok(mut cache) = state.last_layout_rects.write() {
        cache.insert(label.to_string(), key);
    }
}

pub fn sync_layout(app: &AppHandle, state: &Arc<AppState>) {
    let Some(win) = app.get_window("main") else {
        return;
    };
    if win.is_minimized().unwrap_or(false) {
        return;
    }
    let Ok(phys) = win.inner_size() else {
        return;
    };
    if phys.width < 100 || phys.height < 100 {
        return;
    }

    let insets = state.insets.read().map(|g| *g).unwrap_or_default();
    let active_id = state.active_tab_id.read().ok().and_then(|g| g.clone());
    let html_fs_tid = state
        .html_fullscreen_tab_id
        .read()
        .ok()
        .and_then(|g| g.clone());
    let is_html_fs_active = html_fs_tid.is_some() && html_fs_tid == active_id;

    let mut chrome_was_reshown = false;
    if let Some(chrome_wv) = app.get_webview("chrome") {
        let chrome_visible = !is_html_fs_active;
        let cw = phys.width.max(1);
        let ch = phys.height.max(1);
        let ckey = (0, 0, cw as i32, ch as i32, chrome_visible);
        let changed = state
            .last_layout_rects
            .read()
            .map(|c| c.get("chrome") != Some(&ckey))
            .unwrap_or(true);
        if changed {
            if chrome_visible {
                let _ = chrome_wv.set_position(PhysicalPosition::new(0i32, 0i32));
                let _ = chrome_wv.set_size(PhysicalSize::new(cw, ch));
                let _ = chrome_wv.show();
                send_chrome_webview_to_bottom(&chrome_wv);
                chrome_was_reshown = true;
            } else {
                let _ = chrome_wv.hide();
            }
            if let Ok(mut c) = state.last_layout_rects.write() {
                c.insert("chrome".to_string(), ckey);
            }
        }
    }

    if chrome_was_reshown {
        if let Some(ref aid) = active_id {
            if let Some(alabel) = current_webview_label_for_tab(state, aid) {
                if let Ok(mut c) = state.last_layout_rects.write() {
                    c.remove(&alabel);
                }
            }
        }
    }

    let tabs = state.tabs.read().map(|g| g.clone()).unwrap_or_default();
    let live: Vec<String> = state
        .live_webviews
        .read()
        .map(|g| g.iter().cloned().collect())
        .unwrap_or_default();

    let (x, y, w, h) = if is_html_fs_active {
        (0i32, 0i32, phys.width.max(1), phys.height.max(1))
    } else {
        let gem_open = state.gemini_open.load(Ordering::Relaxed);
        let gem_docked = state.gemini_docked.load(Ordering::Relaxed);
        let gem_w = state.gemini_width.read().map(|g| *g).unwrap_or(480.0);
        let extra_right = if gem_open && gem_docked { gem_w } else { 0.0 };
        let Some(rect) = compute_content_physical_rect_with_right(app, insets, extra_right) else {
            return;
        };
        rect
    };

    for tid in live {
        let Some(label) = current_webview_label_for_tab(state, &tid) else {
            if let Ok(mut live_w) = state.live_webviews.write() {
                live_w.remove(&tid);
            }
            continue;
        };
        let Some(wv) = app.get_webview(&label) else {
            if let Ok(mut live_w) = state.live_webviews.write() {
                live_w.remove(&tid);
            }
            continue;
        };
        let tab_opt = tabs.iter().find(|t| t.id == tid);
        let should_show = (is_html_fs_active || !insets.overlay_active)
            && active_id.as_deref() == Some(tid.as_str())
            && tab_opt
                .map(|t| !omnibox::is_internal_url(&t.url) && !t.is_sleeping)
                .unwrap_or(false);

        apply_webview_rect_cached(app, state, &tid, &label, &wv, x, y, w, h, should_show);
    }

    sync_gemini_sheet(app, state);
}

pub fn gemini_bar_state_json(state: &Arc<AppState>) -> serde_json::Value {
    let cfg = state.settings.read().map(|g| g.clone()).unwrap_or_default();
    serde_json::json!({
        "open": state.gemini_open.load(Ordering::Relaxed),
        "docked": state.gemini_docked.load(Ordering::Relaxed),
        "width": state.gemini_width.read().map(|g| *g).unwrap_or(480.0),
        "theme": cfg.theme,
        "accentColor": cfg.accent_color,
    })
}

fn compute_gemini_sheet_geom(
    app: &AppHandle,
    state: &Arc<AppState>,
) -> Option<(PhysicalPosition<i32>, f64, f64, f64)> {
    let main_win = app.get_window("main")?;
    if main_win.is_minimized().unwrap_or(false) {
        return None;
    }
    let scale = window_scale_factor(&main_win);
    let inner_pos = main_win.inner_position().ok()?;
    let phys = main_win.inner_size().ok()?;
    if phys.width < 100 || phys.height < 100 {
        return None;
    }
    let win_w = (phys.width as f64) / scale;
    let win_h = (phys.height as f64) / scale;
    let insets = state.insets.read().map(|g| *g).unwrap_or_default();
    let base_top = if insets.panel_top > 0.0 {
        insets.panel_top
    } else if insets.top > 0.0 {
        insets.top
    } else {
        84.0
    };
    let desired_w = state.gemini_width.read().map(|g| *g).unwrap_or(480.0);
    let docked = state.gemini_docked.load(Ordering::Relaxed);
    let right_gap = if docked { 0.0 } else { 16.0 };
    let bottom_gap = if docked { 0.0 } else { 12.0 };
    let gw = desired_w.clamp(360.0, (win_w - 140.0).max(360.0)).floor();
    let gh = (win_h - base_top - bottom_gap).floor().max(240.0);
    let gx_phys = inner_pos.x + ((win_w - gw - right_gap).max(0.0) * scale).round() as i32;
    let gy_phys = inner_pos.y + (base_top * scale).round() as i32;
    Some((PhysicalPosition::new(gx_phys, gy_phys), gw, gh, scale))
}

pub fn sync_gemini_sheet(app: &AppHandle, state: &Arc<AppState>) {
    let Some(sheet) = app.get_window("gemini-sheet") else {
        return;
    };
    let insets = state.insets.read().map(|g| *g).unwrap_or_default();
    let in_html_fs = state
        .html_fullscreen_tab_id
        .read()
        .ok()
        .and_then(|g| g.clone())
        .is_some();
    let open = !in_html_fs && state.gemini_open.load(Ordering::Relaxed) && !insets.overlay_active;
    if !open {
        if sheet.is_visible().unwrap_or(false) {
            let _ = sheet.hide();
        }
        return;
    }
    let Some((pos, gw, gh, _scale)) = compute_gemini_sheet_geom(app, state) else {
        let _ = sheet.hide();
        return;
    };

    let bar_h: f64 = 42.0;
    let key = (pos.x, pos.y, gw as i32, gh as i32, true);
    let changed = state
        .last_layout_rects
        .read()
        .map(|c| c.get("gemini-sheet") != Some(&key))
        .unwrap_or(true);
    if changed {
        let _ = sheet.set_size(LogicalSize::new(gw, gh));
        let _ = sheet.set_position(pos);
        if let Some(bar_wv) = app.get_webview("gemini-bar") {
            let _ = bar_wv.set_position(LogicalPosition::new(0.0, 0.0));
            let _ = bar_wv.set_size(LogicalSize::new(gw, bar_h));
        }
        if let Some(gem_wv) = app.get_webview("panel-gemini") {
            let _ = gem_wv.set_position(LogicalPosition::new(0.0, bar_h));
            let _ = gem_wv.set_size(LogicalSize::new(gw, (gh - bar_h).max(120.0)));
        }
        if let Ok(mut c) = state.last_layout_rects.write() {
            c.insert("gemini-sheet".to_string(), key);
        }
    }
    if !sheet.is_visible().unwrap_or(false) {
        let _ = sheet.show();
    }
}

pub fn focus_chrome_webview(app: &AppHandle) {
    if let Some(chrome_wv) = app.get_webview("chrome") {
        let _ = chrome_wv.set_focus();
    }
}

pub fn ensure_gemini_webview(app: &AppHandle, state: &Arc<AppState>) -> Result<(), String> {
    if app.get_window("gemini-sheet").is_some() && app.get_webview("panel-gemini").is_some() {
        sync_gemini_sheet(app, state);
        let _ = app.emit_to("gemini-bar", "gemini:bar_state", gemini_bar_state_json(state));
        return Ok(());
    }

    let main_win = app
        .get_window("main")
        .ok_or_else(|| "Main window not initialized".to_string())?;
    let (pos, gw, gh, _scale) = compute_gemini_sheet_geom(app, state)
        .unwrap_or((PhysicalPosition::new(840, 120), 450.0, 720.0, 1.0));
    let bar_h: f64 = 42.0;

    let sheet = WindowBuilder::new(app, "gemini-sheet")
        .title("Gemini")
        .inner_size(gw, gh)
        .decorations(false)
        .resizable(false)
        .skip_taskbar(true)
        .shadow(true)
        .visible(false)
        .parent(&main_win)
        .map_err(|e| format!("Failed to attach Gemini sheet parent: {}", e))?
        .build()
        .map_err(|e| format!("Failed to create Gemini sheet: {}", e))?;

    let _ = sheet.set_position(pos);

    let _bar = sheet
        .add_child(
            WebviewBuilder::new("gemini-bar", WebviewUrl::App("gemini-bar.html".into())),
            LogicalPosition::new(0.0, 0.0),
            LogicalSize::new(gw, bar_h),
        )
        .map_err(|e| format!("Failed to create Gemini bar: {}", e))?;

    let gemini_url_str = format!("https://{}{}", "gemini.google.com", "/app");
    let parsed = Url::parse(&gemini_url_str).map_err(|e| e.to_string())?;
    let gem_tok = generate_bridge_token();
    let gem_detect_js = format!(
        r#"(function(){{
  if (window.__lumaGemAccInit) return;
  window.__lumaGemAccInit = true;
  let lastSig = '';
  const scan = () => {{
    try {{
      let email = '', name = '', avatarUrl = '';
      const gH1 = '.' + 'google' + 'usercontent.com';
      const gH2 = '.' + 'gg' + 'pht.com';
      const isAv = (u) => {{
        const s = String(u || '');
        if (!s.startsWith('https://')) return false;
        try {{
          const p = new URL(s);
          const h = p.hostname.toLowerCase();
          if (h.endsWith(gH1)) return p.pathname.startsWith('/ogw/') || p.pathname.startsWith('/a/') || p.pathname.startsWith('/a-/');
          if (h.endsWith(gH2)) return true;
        }} catch (_) {{}}
        return false;
      }};
      const els = document.querySelectorAll('a[aria-label*="Google Account"], button[aria-label*="Google Account"], a[href*="SignOutOptions"], a[aria-label*="@"]');
      for (const el of els) {{
        const lbl = String(el.getAttribute('aria-label') || '').trim();
        const m = lbl.match(/[a-zA-Z0-9._%+\-]+@[a-zA-Z0-9.\-]+\.[a-zA-Z]{{2,}}/);
        if (m) {{
          email = m[0].toLowerCase();
          name = lbl.replace(/^Google Account\s*:\s*/i, '').replace(m[0], '').replace(/[()\n\r]+/g, ' ').trim();
          const img = el.querySelector('img[src]');
          if (img && isAv(img.src)) avatarUrl = String(img.src);
          break;
        }}
      }}
      if (!avatarUrl) {{
        const im = document.querySelector('img[src*="googleusercontent"]');
        if (im && isAv(im.src)) avatarUrl = String(im.src);
      }}
      if (email || avatarUrl) {{
        const sig = email + '|' + name + '|' + avatarUrl;
        if (sig !== lastSig) {{
          lastSig = sig;
          const orig = document.title;
          document.title = '__LUMA_GEM_GA_{tok}__' + JSON.stringify({{ email, name, avatarUrl }});
          setTimeout(() => {{ try {{ document.title = orig; }} catch(_) {{}} }}, 15);
        }}
      }}
    }} catch (_) {{}}
  }};
  setTimeout(scan, 1000);
  setTimeout(scan, 2600);
  setTimeout(scan, 5000);
}})();"#,
        tok = gem_tok
    );
    let gem_prefix = format!("__LUMA_GEM_GA_{}__", gem_tok);
    let ga_state = state.clone();
    let ga_app = app.clone();
    let mut builder = WebviewBuilder::new("panel-gemini", WebviewUrl::External(parsed))
        .disable_drag_drop_handler()
        .initialization_script(&gem_detect_js)
        .on_document_title_changed(move |wv, title| {
            if let Some(ga_json) = title.strip_prefix(&gem_prefix) {
                let is_google = wv
                    .url()
                    .ok()
                    .filter(|u| u.scheme() == "https")
                    .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                    .map(|h| h == "google.com" || h.ends_with(".google.com"))
                    .unwrap_or(false);
                if is_google {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(ga_json) {
                        let email = val.get("email").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
                        let name = val.get("name").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
                        let avatar_url = val.get("avatarUrl").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
                        if (!email.is_empty() && email.contains('@')) || !avatar_url.is_empty() {
                            let st_bg = ga_state.storage.clone();
                            let app_bg = ga_app.clone();
                            tauri::async_runtime::spawn(async move {
                                let data_url = if !avatar_url.is_empty() {
                                    crate::commands::fetch_google_avatar_data_url(&avatar_url).await
                                } else {
                                    None
                                };
                                if let Ok(next_state) = st_bg.upsert_google_account(&email, &name, data_url.as_deref()) {
                                    let _ = app_bg.emit_to("chrome", "google_accounts:updated", &next_state);
                                }
                            });
                        }
                    }
                }
            }
        });

    let profile_dir = state.storage.data_dir.join("web-profile");
    let _ = std::fs::create_dir_all(&profile_dir);
    builder = builder.data_directory(profile_dir);

    #[cfg(target_os = "windows")]
    {
        builder = builder
            .additional_browser_args("--disable-blink-features=AutomationControlled --enable-smooth-scrolling")
            .browser_extensions_enabled(true);
    }

    let nw_app = app.clone();
    let nw_state = state.clone();
    builder = builder.on_new_window(move |target_url, _features| {
        let url_str = target_url.to_string();
        if !is_allowed_web_navigation_url(&url_str) {
            return NewWindowResponse::Deny;
        }
        if url_str == "about:blank" || crate::shield::is_sensitive_challenge_or_auth_url(&url_str) {
            return NewWindowResponse::Allow;
        }
        let app_c = nw_app.clone();
        let state_c = nw_state.clone();
        tauri::async_runtime::spawn(async move {
            let _ = create_tab(&app_c, &state_c, Some(url_str), false, true, None);
        });
        NewWindowResponse::Deny
    });

    let wv = sheet
        .add_child(
            builder,
            LogicalPosition::new(0.0, bar_h),
            LogicalSize::new(gw, (gh - bar_h).max(120.0)),
        )
        .map_err(|e| format!("Failed to create Gemini panel: {}", e))?;
    let _ = wv.set_zoom(0.90);
    sync_native_ubol_on_webview(&wv, app.clone(), state.clone(), false, false, None);

    if let Ok(mut c) = state.last_layout_rects.write() {
        c.remove("gemini-sheet");
    }

    sync_gemini_sheet(app, state);
    let _ = app.emit_to("gemini-bar", "gemini:bar_state", gemini_bar_state_json(state));
    Ok(())
}

pub fn set_gemini_panel_open(
    app: &AppHandle,
    state: &Arc<AppState>,
    open: bool,
) -> Result<serde_json::Value, String> {
    state.gemini_open.store(open, Ordering::Relaxed);
    let bar_state = gemini_bar_state_json(state);
    let _ = app.emit_to("chrome", "gemini:state", &bar_state);

    if !open {
        if let Some(sheet) = app.get_window("gemini-sheet") {
            let _ = sheet.hide();
        }
        if state.gemini_docked.load(Ordering::Relaxed) {
            sync_layout(app, state);
        }
        return Ok(bar_state);
    }

    // Ensure the owned sheet exists and is positioned at exact final geometry BEFORE showing (zero bounce / zero reflow)
    ensure_gemini_webview(app, state)?;

    if state.gemini_docked.load(Ordering::Relaxed) {
        sync_layout(app, state);
    } else {
        sync_gemini_sheet(app, state);
    }

    let _ = app.emit_to("gemini-bar", "gemini:bar_state", &bar_state);
    Ok(bar_state)
}

pub fn create_tab(
    app: &AppHandle,
    state: &Arc<AppState>,
    raw_url: Option<String>,
    incognito: bool,
    activate: bool,
    group_id: Option<String>,
) -> Result<TabInfo, String> {
    let settings = state.settings.read().map(|g| g.clone()).unwrap_or_default();
    let mut resolved = match raw_url {
        Some(u) if !u.trim().is_empty() => omnibox::resolve_input(&u, &settings),
        _ => "luma://newtab".into(),
    };
    if settings.safe_browsing_enabled && !omnibox::is_internal_url(&resolved) {
        if let Some(hit) = state.safe_browsing.read().ok().and_then(|sb| sb.check_url(&resolved)) {
            state.total_blocked.fetch_add(1, Ordering::Relaxed);
            resolved = crate::safebrowsing::build_blocked_internal_url(&hit);
        }
    }

    let tab_id = Uuid::new_v4().simple().to_string()[..12].to_string();
    let is_internal = omnibox::is_internal_url(&resolved);
    let title = if is_internal {
        omnibox::internal_page_title(&resolved)
    } else {
        extract_host(&resolved).unwrap_or_else(|| resolved.clone())
    };
    let host_zoom = extract_host(&resolved)
        .and_then(|h| state.storage.get_domain_zoom(&h))
        .unwrap_or(settings.default_zoom);

    let tab = TabInfo {
        id: tab_id.clone(),
        title,
        url: resolved.clone(),
        favicon: omnibox::favicon_url_for(&resolved),
        is_loading: !is_internal,
        is_pinned: false,
        is_muted: false,
        is_incognito: incognito,
        is_sleeping: false,
        group_id,
        zoom: host_zoom,
        can_go_back: false,
        can_go_forward: false,
        blocked_count: 0,
        ext_blocked_count: 0,
        last_active_ts: Utc::now().timestamp(),
    };

    {
        let mut tabs = state.tabs.write().map_err(|e| e.to_string())?;
        tabs.push(tab.clone());
    }
    {
        let mut hist = state.tab_history.write().map_err(|e| e.to_string())?;
        hist.insert(
            tab_id.clone(),
            (
                vec![TabHistoryEntry {
                    url: resolved.clone(),
                    wv_gen: 0,
                }],
                0,
            ),
        );
    }

    if activate {
        if let Ok(mut active) = state.active_tab_id.write() {
            *active = Some(tab_id.clone());
        }
    }

    if !is_internal {
        ensure_tab_webview(app, state, &tab_id, &resolved, incognito, host_zoom)?;
    }

    sync_layout(app, state);
    if activate && is_internal {
        focus_chrome_webview(app);
    }
    state.emit_state_and_persist(app);
    Ok(tab)
}


pub fn ensure_tab_webview(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
    target_url: &str,
    incognito: bool,
    zoom: f64,
) -> Result<(), String> {
    if let Some(existing_label) = current_webview_label_for_tab(state, tab_id) {
        if app.get_webview(&existing_label).is_some() {
            if let Ok(mut live) = state.live_webviews.write() {
                live.insert(tab_id.to_string());
            }
            if let Ok(mut c) = state.last_layout_rects.write() {
                c.remove(&existing_label);
            }
            return Ok(());
        }
        // Stale generation entry whose WebView was already torn down; clean up and recreate.
        close_tab_webview_instance(app, state, tab_id);
    }

    if !is_allowed_web_navigation_url(target_url) {
        return Err("Blocked navigation to unsupported or restricted URL scheme".into());
    }
    let parsed = Url::parse(target_url).map_err(|e| format!("Invalid URL {}: {}", target_url, e))?;
    let win = app
        .get_window("main")
        .ok_or_else(|| "Main window not initialized".to_string())?;

    let wv_gen = state.next_wv_gen.fetch_add(1, Ordering::SeqCst);
    let label = webview_label_for_tab_gen(tab_id, wv_gen);

    let insets = state.insets.read().map(|g| *g).unwrap_or_default();
    let (x, y, w, h) = compute_content_physical_rect(app, insets).unwrap_or((0, 112, 1280, 720));
    let settings = state.settings.read().map(|g| g.clone()).unwrap_or_default();

    let bridge_token = generate_bridge_token();
    if let Ok(mut tok_map) = state.tab_bridge_tokens.write() {
        tok_map.insert(tab_id.to_string(), bridge_token.clone());
    }
    let bridge_script = build_page_bridge_init_script(&bridge_token);

    let mut builder = WebviewBuilder::new(&label, WebviewUrl::External(parsed))
        .incognito(incognito)
        .disable_drag_drop_handler()
        .initialization_script(&bridge_script);


    let us_css_script = build_userscript_css_init_script(state);
    if !us_css_script.is_empty() {
        builder = builder.initialization_script(&us_css_script);
    }

    if !incognito {
        let profile_dir = state.storage.data_dir.join("web-profile");
        let _ = std::fs::create_dir_all(&profile_dir);
        builder = builder.data_directory(profile_dir);
    }

    #[cfg(target_os = "windows")]
    {
        builder = builder.additional_browser_args("--disable-blink-features=AutomationControlled --enable-smooth-scrolling");
        if !incognito {
            builder = builder.browser_extensions_enabled(true);
        }
    }

    if !settings.user_agent_override.trim().is_empty() {
        builder = builder.user_agent(settings.user_agent_override.trim());
    }

    {
        let nav_state = state.clone();
        let nav_app = app.clone();
        let nav_tid = tab_id.to_string();
        builder = builder.on_navigation(move |nav_url| {
            let url_str = nav_url.as_str();
            let is_safe_blob = url_str
                .strip_prefix("blob:")
                .map(is_allowed_web_navigation_url)
                .unwrap_or(false);
            if !is_safe_blob && !is_allowed_web_navigation_url(url_str) {
                return false;
            }
            let cfg = nav_state
                .settings
                .read()
                .map(|g| g.clone())
                .unwrap_or_default();

            if cfg.safe_browsing_enabled {
                if let Some(hit) = nav_state.safe_browsing.read().ok().and_then(|sb| sb.check_url(url_str)) {
                    nav_state.total_blocked.fetch_add(1, Ordering::Relaxed);
                    let blocked_page = crate::safebrowsing::build_blocked_internal_url(&hit);
                    let app_c = nav_app.clone();
                    let state_c = nav_state.clone();
                    let tid_c = nav_tid.clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = navigate_tab(&app_c, &state_c, &tid_c, &blocked_page);
                    });
                    return false;
                }
            }

            true
        });
    }

    {
        let nw_state = state.clone();
        let nw_app = app.clone();
        let nw_incognito = incognito;
        builder = builder.on_new_window(move |target_url, _features| {
            let url_str = target_url.to_string();
            if !is_allowed_web_navigation_url(&url_str) {
                return NewWindowResponse::Deny;
            }
            let cfg = nw_state
                .settings
                .read()
                .map(|g| g.clone())
                .unwrap_or_default();

            if cfg.safe_browsing_enabled {
                if let Some(hit) = nw_state.safe_browsing.read().ok().and_then(|sb| sb.check_url(&url_str)) {
                    nw_state.total_blocked.fetch_add(1, Ordering::Relaxed);
                    let blocked_page = crate::safebrowsing::build_blocked_internal_url(&hit);
                    let app_clone = nw_app.clone();
                    let state_clone = nw_state.clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = create_tab(&app_clone, &state_clone, Some(blocked_page), nw_incognito, true, None);
                    });
                    return NewWindowResponse::Deny;
                }
            }

            // Allow native popups for OAuth login & CAPTCHA challenge flows so window.opener stays intact
            if url_str == "about:blank" || crate::shield::is_sensitive_challenge_or_auth_url(&url_str) {
                return NewWindowResponse::Allow;
            }

            let app_clone = nw_app.clone();
            let state_clone = nw_state.clone();
            tauri::async_runtime::spawn(async move {
                let _ = create_tab(&app_clone, &state_clone, Some(url_str), nw_incognito, true, None);
            });
            NewWindowResponse::Deny
        });
    }

    {
        let pl_state = state.clone();
        let pl_app = app.clone();
        let pl_tid = tab_id.to_string();
        let pl_incognito = incognito;
        builder = builder.on_page_load(move |wv, payload| {
            if !is_current_tab_gen(&pl_state, &pl_tid, wv_gen) {
                return;
            }
            let url_str = payload.url().to_string();
            match payload.event() {
                PageLoadEvent::Started => {
                    if let Ok(mut lc) = pl_state.tab_lifecycle.write() {
                        lc.mark_load_progress(&pl_tid, wv_gen);
                    }
                    if let Ok(mut tabs) = pl_state.tabs.write() {
                        if let Some(t) = tabs.iter_mut().find(|t| t.id == pl_tid) {
                            t.is_loading = true;
                            t.url = url_str.clone();
                            t.favicon = omnibox::favicon_url_for(&url_str);
                            t.blocked_count = 0;
                            t.ext_blocked_count = 0;
                        }
                    }
                    #[cfg(not(target_os = "windows"))]
                    push_tab_history(&pl_state, &pl_tid, &url_str);
                    pl_state.emit_state(&pl_app);
                }
                PageLoadEvent::Finished => {
                    if let Ok(mut lc) = pl_state.tab_lifecycle.write() {
                        lc.mark_load_finished(&pl_tid, wv_gen);
                    }
                    let mut page_title = String::new();
                    let mut muted = false;
                    let mut desired_zoom = 1.0;

                    if let Ok(mut tabs) = pl_state.tabs.write() {
                        if let Some(t) = tabs.iter_mut().find(|t| t.id == pl_tid) {
                            t.is_loading = false;
                            t.url = url_str.clone();
                            t.favicon = omnibox::favicon_url_for(&url_str);
                            if t.title.is_empty() || t.title == "New Tab" {
                                t.title = extract_host(&url_str).unwrap_or_else(|| url_str.clone());
                            }
                            page_title = t.title.clone();
                            muted = t.is_muted;
                            desired_zoom = extract_host(&url_str)
                                .and_then(|h| pl_state.storage.get_domain_zoom(&h))
                                .unwrap_or(t.zoom);
                            t.zoom = desired_zoom;
                        }
                    }

                    if !pl_incognito {
                        let fav = omnibox::favicon_url_for(&url_str);
                        let st_bg = pl_state.storage.clone();
                        let u_bg = url_str.clone();
                        let t_bg = page_title.clone();
                        tauri::async_runtime::spawn_blocking(move || {
                            let _ = st_bg.record_visit(&u_bg, &t_bg, fav.as_deref());
                        });
                    }

                    if (desired_zoom - 1.0).abs() > 0.01 {
                        let _ = wv.set_zoom(desired_zoom);
                    }

                    inject_page_scripts(&wv, &pl_state, &pl_tid, &url_str, muted);
                    pl_state.emit_state(&pl_app);
                }
            }
        });
    }

    {
        let dt_state = state.clone();
        let dt_app = app.clone();
        let dt_tid = tab_id.to_string();
        let dt_incognito = incognito;
        builder = builder.on_document_title_changed(move |wv, title| {
            if !is_current_tab_gen(&dt_state, &dt_tid, wv_gen) {
                return;
            }
            if let Some(sig_rest) = title.strip_prefix("__LUMA_SIG_") {
                let expected_tok = dt_state
                    .tab_bridge_tokens
                    .read()
                    .ok()
                    .and_then(|m| m.get(&dt_tid).cloned());
                if let Some(tok) = expected_tok {
                    if let Some(after_tok) = sig_rest
                        .strip_prefix(&tok)
                        .and_then(|r| r.strip_prefix("__"))
                    {

                        if let Some(fs_val) = after_tok.strip_prefix("FULLSCREEN__") {
                            let entering = fs_val.trim() == "1";
                            let app_f = dt_app.clone();
                            let state_f = dt_state.clone();
                            let tid_f = dt_tid.clone();
                            tauri::async_runtime::spawn(async move {
                                handle_tab_html_fullscreen(&app_f, &state_f, &tid_f, entering);
                            });
                            return;
                        }

                        if let Some(payload) = after_tok.strip_prefix("RCLICK__") {
                            if let Ok(val) = serde_json::from_str::<serde_json::Value>(payload) {
                                let trusted_page_url = wv.url().ok().map(|u| u.to_string()).unwrap_or_default();
                                let raw_link = val.get("linkUrl").and_then(|v| v.as_str()).unwrap_or("");
                                let safe_link = if is_allowed_web_navigation_url(raw_link) && !raw_link.eq_ignore_ascii_case("about:blank") {
                                    raw_link.to_string()
                                } else {
                                    String::new()
                                };
                                let ctx = PageContextMenuData {
                                    tab_id: dt_tid.clone(),
                                    selection: val.get("selection").and_then(|v| v.as_str()).unwrap_or("").chars().take(3000).collect(),
                                    link_url: safe_link,
                                    page_title: val.get("pageTitle").and_then(|v| v.as_str()).unwrap_or("").chars().take(256).collect(),
                                    page_url: trusted_page_url,
                                    client_x: val.get("clientX").and_then(|v| v.as_f64()).unwrap_or(120.0).clamp(0.0, 8000.0),
                                    client_y: val.get("clientY").and_then(|v| v.as_f64()).unwrap_or(120.0).clamp(0.0, 8000.0),
                                };
                                let app_m = dt_app.clone();
                                let state_m = dt_state.clone();
                                tauri::async_runtime::spawn(async move {
                                    let _ = crate::menus::show_page_context_menu(&app_m, &state_m, ctx);
                                });
                            }
                            return;
                        }

                        if let Some(ext_id_raw) = after_tok.strip_prefix("EXT_INSTALL__") {
                            let live_url = wv.url().ok().map(|u| u.to_string()).unwrap_or_default();
                            if is_chrome_web_store_url(&live_url) {
                                let ext_id = ext_id_raw.trim().to_string();
                                let app_e = dt_app.clone();
                                let state_e = dt_state.clone();
                                let tid_e = dt_tid.clone();
                                let _ = app_e.emit_to("chrome", "ui:toast", "Installing extension in Luma...".to_string());
                                tauri::async_runtime::spawn(async move {
                                    match crate::commands::install_chrome_webstore_extension_core(&app_e, &state_e, ext_id).await {
                                        Ok(res) => {
                                            let _ = app_e.emit_to("chrome", "ui:toast", res.message);
                                            let _ = app_e.emit_to("chrome", "extensions:updated", true);
                                            if let Some(tab_wv) = get_tab_webview(&app_e, &state_e, &tid_e) {
                                                let _ = tab_wv.eval(r#"document.querySelectorAll('[data-luma-install-btn="1"]').forEach(b => { b.textContent = 'Installed in Luma'; });"#);
                                            }
                                        }
                                        Err(err) => {
                                            let _ = app_e.emit_to("chrome", "ui:toast", err);
                                        }
                                    }
                                });
                            }
                            return;
                        }

                        if let Some(fav_url_raw) = after_tok.strip_prefix("FAVICON__") {
                            let live_url = wv.url().ok().map(|u| u.to_string()).unwrap_or_default();
                            let fav_url = fav_url_raw.trim().to_string();
                            if is_allowed_web_navigation_url(&fav_url) && !fav_url.eq_ignore_ascii_case("about:blank") {
                                if let Some(host) = extract_host(&live_url) {
                                    let norm_host = crate::shield::normalize_domain(&host);
                                    let fav_l = fav_url.to_ascii_lowercase();
                                    let is_dynamic_status_icon = norm_host == "github.com"
                                        || fav_l.contains("favicon-success")
                                        || fav_l.contains("favicon-failure")
                                        || fav_l.contains("favicon-pending")
                                        || fav_l.contains("favicon-error")
                                        || fav_l.contains("status-icon");
                                    if !is_dynamic_status_icon && !norm_host.is_empty() && !crate::shield::is_local_or_lan_host(&norm_host) {
                                        let st_bg = dt_state.storage.clone();
                                        let app_bg = dt_app.clone();
                                        tauri::async_runtime::spawn(async move {
                                            if let Some(data_url) = crate::commands::fetch_direct_favicon_url(&fav_url).await {
                                                let _ = st_bg.save_cached_favicon(&norm_host, &data_url);
                                                let _ = app_bg.emit_to(
                                                    "chrome",
                                                    "favicons:updated",
                                                    serde_json::json!({
                                                        "host": norm_host,
                                                        "dataUrl": data_url
                                                    }),
                                                );
                                            }
                                        });
                                    }
                                }
                            }
                            return;
                        }

                        if let Some(ga_json) = after_tok.strip_prefix("GACCOUNT__") {
                            let live_url = wv.url().ok().map(|u| u.to_string()).unwrap_or_default();
                            let is_google_origin = Url::parse(&live_url)
                                .ok()
                                .filter(|u| u.scheme() == "https")
                                .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                                .map(|h| {
                                    h == "google.com"
                                        || h.ends_with(".google.com")
                                        || h == "youtube.com"
                                        || h.ends_with(".youtube.com")
                                })
                                .unwrap_or(false);
                            if is_google_origin && !dt_incognito {
                                if let Ok(val) = serde_json::from_str::<serde_json::Value>(ga_json) {
                                    let email = val
                                        .get("email")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .trim()
                                        .to_string();
                                    let name = val
                                        .get("name")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .trim()
                                        .to_string();
                                    let avatar_url = val
                                        .get("avatarUrl")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .trim()
                                        .to_string();
                                    if (!email.is_empty() && email.contains('@')) || !avatar_url.is_empty() {
                                        let st_bg = dt_state.storage.clone();
                                        let app_bg = dt_app.clone();
                                        tauri::async_runtime::spawn(async move {
                                            let data_url = if !avatar_url.is_empty() {
                                                crate::commands::fetch_google_avatar_data_url(&avatar_url).await
                                            } else {
                                                None
                                            };
                                            if let Ok(next_state) = st_bg.upsert_google_account(
                                                &email,
                                                &name,
                                                data_url.as_deref(),
                                            ) {
                                                let _ = app_bg.emit_to(
                                                    "chrome",
                                                    "google_accounts:updated",
                                                    &next_state,
                                                );
                                            }
                                        });
                                    }
                                }
                            }
                            return;
                        }

                        if let Some(cred_json) = after_tok.strip_prefix("CRED_CAPTURE__") {
                            if dt_incognito {
                                return;
                            }
                            let live_url = wv.url().ok().map(|u| u.to_string()).unwrap_or_default();
                            let Ok(parsed_live) = Url::parse(&live_url) else {
                                return;
                            };
                            let Some(host) = parsed_live.host_str().map(|h| h.to_ascii_lowercase()) else {
                                return;
                            };
                            let is_secure = parsed_live.scheme() == "https"
                                || (parsed_live.scheme() == "http"
                                    && (host == "localhost" || host == "127.0.0.1"));
                            if !is_secure {
                                return;
                            }
                            if let Ok(val) = serde_json::from_str::<serde_json::Value>(cred_json) {
                                let username = val
                                    .get("username")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .trim()
                                    .chars()
                                    .take(256)
                                    .collect::<String>();
                                let password = val
                                    .get("password")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .chars()
                                    .take(512)
                                    .collect::<String>();
                                if password.len() < 2 {
                                    return;
                                }
                                let origin = parsed_live.origin().ascii_serialization();
                                let reg_domain = crate::vault::registrable_domain(&host);
                                let existing_logins = dt_state.storage.get_logins("").unwrap_or_default();
                                let mut exact_match = false;
                                let mut existing_id: Option<String> = None;
                                for entry in existing_logins {
                                    let entry_host = Url::parse(&entry.url)
                                        .ok()
                                        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                                        .unwrap_or_else(|| entry.url.to_ascii_lowercase());
                                    if crate::vault::registrable_domain(&entry_host) == reg_domain {
                                        let same_user = entry.username.eq_ignore_ascii_case(&username);
                                        if same_user && entry.password == password {
                                            exact_match = true;
                                            break;
                                        }
                                        if same_user && existing_id.is_none() {
                                            existing_id = Some(entry.id);
                                        }
                                    }
                                }
                                if !exact_match {
                                    let _ = dt_app.emit_to(
                                        "chrome",
                                        "vault:prompt_save",
                                        serde_json::json!({
                                            "tabId": dt_tid,
                                            "url": origin,
                                            "host": host,
                                            "registrableDomain": reg_domain,
                                            "username": username,
                                            "password": password,
                                            "existingId": existing_id,
                                            "isUpdate": existing_id.is_some()
                                        }),
                                    );
                                }
                            }
                            return;
                        }
                    }
                }
                return;
            }

            if let Some(rest) = title.strip_prefix("__LUMA_CTX_") {
                if let Some((nonce, payload)) = rest.split_once("__") {
                    let tx_opt = dt_state
                        .pending_page_capture
                        .write()
                        .ok()
                        .and_then(|mut g| {
                            if g.as_ref()
                                .map(|(tid, n, _)| tid == &dt_tid && n == nonce)
                                .unwrap_or(false)
                            {
                                g.take().map(|(_, _, tx)| tx)
                            } else {
                                None
                            }
                        });
                    if let Some(tx) = tx_opt {
                        let _ = tx.send(payload.to_string());
                    }
                }
                return;
            }

            let clean = title.trim().to_string();
            if clean.is_empty() {
                return;
            }
            let live_url = wv.url().ok().map(|u| u.to_string());
            let mut url_for_hist = None;
            let mut changed = false;
            if let Ok(mut tabs) = dt_state.tabs.write() {
                if let Some(t) = tabs.iter_mut().find(|t| t.id == dt_tid) {
                    if t.title != clean {
                        t.title = clean.clone();
                        changed = true;
                    }
                    if let Some(ref lu) = live_url {
                        if lu.starts_with("http://") || lu.starts_with("https://") {
                            if t.url != *lu {
                                t.url = lu.clone();
                                t.favicon = omnibox::favicon_url_for(lu);
                                changed = true;
                            }
                        }
                    }
                    url_for_hist = Some(t.url.clone());
                }
            }
            if !changed {
                return;
            }
            if !dt_incognito {
                if let Some(u) = url_for_hist {
                    let st_bg = dt_state.storage.clone();
                    let t_bg = clean.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        let _ = st_bg.update_history_title(&u, &t_bg);
                    });
                }
            }
            dt_state.emit_state(&dt_app);
        });
    }

    {
        let dl_state = state.clone();
        let dl_app = app.clone();
        let dl_incognito = incognito;
        let dl_ids: Arc<RwLock<HashMap<String, String>>> = Arc::new(RwLock::new(HashMap::new()));
        builder = builder.on_download(move |_wv, event| match event {
            DownloadEvent::Requested { url, destination } => {
                let cfg = dl_state
                    .settings
                    .read()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                let mut dl_dir = PathBuf::from(&cfg.download_dir);
                if std::fs::create_dir_all(&dl_dir).is_err() {
                    dl_dir = dirs::download_dir().unwrap_or_else(std::env::temp_dir);
                    let _ = std::fs::create_dir_all(&dl_dir);
                }

                let suggested = destination
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(crate::flow::sanitize_filename)
                    .unwrap_or_else(|| "download.bin".into());

                let dl_url_raw = url.to_string();
                let dl_url_lower = dl_url_raw.to_ascii_lowercase();
                if suggested.to_ascii_lowercase().ends_with(".crx")
                    || dl_url_lower.contains("clients2.google.com/service/update2/crx")
                    || dl_url_lower.contains("clients2.googleusercontent.com/crx")
                {
                    let active_url = dl_state
                        .active_tab_id
                        .read()
                        .ok()
                        .and_then(|aid| aid.clone())
                        .and_then(|aid| {
                            dl_state
                                .tabs
                                .read()
                                .ok()
                                .and_then(|tabs| tabs.iter().find(|t| t.id == aid).map(|t| t.url.clone()))
                        })
                        .unwrap_or_default();
                    let ext_id = if is_chrome_web_store_url(&active_url) {
                        crate::commands::extract_chrome_extension_id(&dl_url_raw)
                            .or_else(|| crate::commands::extract_chrome_extension_id(&active_url))
                    } else {
                        None
                    };
                    if let Some(eid) = ext_id {
                        let app_e = dl_app.clone();
                        let state_e = dl_state.clone();
                        let _ = app_e.emit_to("chrome", "ui:toast", "Installing extension in Luma...".to_string());
                        tauri::async_runtime::spawn(async move {
                            match crate::commands::install_chrome_webstore_extension_core(&app_e, &state_e, eid).await {
                                Ok(res) => {
                                    let _ = app_e.emit_to("chrome", "ui:toast", res.message);
                                    let _ = app_e.emit_to("chrome", "extensions:updated", true);
                                }
                                Err(err) => {
                                    let _ = app_e.emit_to("chrome", "ui:toast", err);
                                }
                            }
                        });
                        return false;
                    }
                }

                if cfg.safe_browsing_enabled && cfg.block_dangerous_downloads {
                    let dl_url_str = url.to_string();
                    if let Some(reason) = dl_state
                        .safe_browsing
                        .read()
                        .ok()
                        .and_then(|sb| sb.check_download(&dl_url_str, &suggested))
                    {
                        dl_state.total_blocked.fetch_add(1, Ordering::Relaxed);
                        let blocked_item = DownloadItem {
                            id: Uuid::new_v4().to_string(),
                            filename: suggested,
                            url: dl_url_str,
                            path: reason,
                            status: "blocked (malware)".into(),
                            size_bytes: 0,
                            started_at: Utc::now().timestamp(),
                            finished_at: Some(Utc::now().timestamp()),
                        };
                        if !dl_incognito {
                            let _ = dl_state.storage.upsert_download(&blocked_item);
                        }
                        let _ = dl_app.emit_to("chrome", "downloads:updated", &blocked_item);
                        dl_state.emit_state(&dl_app);
                        return false;
                    }
                }

                let unique_dest = unique_download_path(&dl_dir, &suggested);
                let filename = unique_dest
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&suggested)
                    .to_string();
                *destination = unique_dest.clone();

                let id = Uuid::new_v4().to_string();
                let url_str = url.to_string();
                if let Ok(mut map) = dl_ids.write() {
                    map.insert(url_str.clone(), id.clone());
                }
                let now_ts = Utc::now().timestamp();
                let item = DownloadItem {
                    id: id.clone(),
                    filename: filename.clone(),
                    url: url_str.clone(),
                    path: unique_dest.to_string_lossy().to_string(),
                    status: "downloading".into(),
                    size_bytes: 0,
                    started_at: now_ts,
                    finished_at: None,
                };
                if let Ok(mut active) = dl_state.active_downloads.write() {
                    active.insert(
                        id.clone(),
                        ActiveDownloadInfo {
                            id: id.clone(),
                            filename: filename.clone(),
                            url: url_str,
                            path: item.path.clone(),
                            received_bytes: 0,
                            total_bytes: 0,
                            started_at: now_ts,
                            incognito: dl_incognito,
                        },
                    );
                }
                if !dl_incognito {
                    let _ = dl_state.storage.upsert_download(&item);
                }
                emit_download_progress_summary(&dl_app, &dl_state);
                let _ = dl_app.emit_to("chrome", "ui:toast", format!("Downloading {}...", item.filename));
                let _ = dl_app.emit_to("chrome", "downloads:updated", &item);
                spawn_download_completion_watcher(dl_app.clone(), dl_state.clone(), id);
                true
            }
            DownloadEvent::Finished { url, path, success } => {
                let url_str = url.to_string();
                let id_hint = dl_ids
                    .write()
                    .ok()
                    .and_then(|mut m| m.remove(&url_str));
                finalize_active_download(
                    &dl_app,
                    &dl_state,
                    id_hint.as_deref(),
                    &url_str,
                    path,
                    success,
                    None,
                );
                true
            }
            _ => true,
        });
    }

    let wv = win
        .add_child(builder, PhysicalPosition::new(x, y), PhysicalSize::new(w, h))
        .map_err(|e| format!("Failed to create tab webview: {}", e))?;

    if let Ok(mut gens) = state.tab_wv_gen.write() {
        gens.insert(tab_id.to_string(), wv_gen);
    }
    if let Ok(mut nh) = state.tab_native_history.write() {
        nh.insert(tab_id.to_string(), (false, false));
    }
    if let Ok(mut crashed) = state.crashed_tabs.write() {
        crashed.remove(tab_id);
    }
    if let Ok(mut map) = state.tab_history.write() {
        if let Some((entries, idx)) = map.get_mut(tab_id) {
            if let Some(cur) = entries.get_mut(*idx) {
                if !omnibox::is_internal_url(&cur.url) {
                    cur.wv_gen = wv_gen;
                }
            }
        }
    }
    compute_tab_nav_caps(state, tab_id);

    attach_native_autofill_settings(&wv, incognito);
    attach_native_download_hooks(&wv, app.clone(), state.clone());
    attach_native_fullscreen_hooks(&wv, app.clone(), state.clone(), tab_id.to_string());
    attach_native_history_hooks(
        &wv,
        app.clone(),
        state.clone(),
        tab_id.to_string(),
        wv_gen,
        incognito,
    );
    attach_native_process_failed_hooks(&wv, app.clone(), state.clone(), tab_id.to_string(), wv_gen);
    if !incognito {
        sync_native_ubol_on_webview(&wv, app.clone(), state.clone(), false, false, None);
    }

    if (zoom - 1.0).abs() > 0.01 {
        let _ = wv.set_zoom(zoom);
    }

    if let Ok(mut c) = state.last_layout_rects.write() {
        c.remove(&label);
    }
    if let Ok(mut live) = state.live_webviews.write() {
        live.insert(tab_id.to_string());
    }

    enforce_webview_budget(app, state);
    Ok(())
}

fn norm_history_url(u: &str) -> &str {
    u.trim_end_matches('/')
}

fn compute_tab_nav_caps(state: &Arc<AppState>, tab_id: &str) -> (bool, bool) {
    let active_gen = state
        .tab_wv_gen
        .read()
        .ok()
        .and_then(|m| m.get(tab_id).copied());
    let (native_back, native_fwd) = state
        .tab_native_history
        .read()
        .ok()
        .and_then(|m| m.get(tab_id).copied())
        .unwrap_or((false, false));

    let (hist_back, hist_fwd) = if let Ok(map) = state.tab_history.read() {
        if let Some((entries, idx)) = map.get(tab_id) {
            if let Some(gen) = active_gen {
                let has_before = entries.iter().take(*idx).any(|e| e.wv_gen != gen);
                let has_after = entries.iter().skip(*idx + 1).any(|e| e.wv_gen != gen);
                (has_before, has_after)
            } else {
                (*idx > 0, *idx + 1 < entries.len())
            }
        } else {
            (false, false)
        }
    } else {
        (false, false)
    };

    let can_back = if active_gen.is_some() {
        native_back || hist_back
    } else {
        hist_back
    };
    let can_fwd = if active_gen.is_some() {
        native_fwd || hist_fwd
    } else {
        hist_fwd
    };

    if let Ok(mut tabs) = state.tabs.write() {
        if let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) {
            t.can_go_back = can_back;
            t.can_go_forward = can_fwd;
        }
    }
    (can_back, can_fwd)
}

fn clear_tab_webview_history_state(state: &Arc<AppState>, tab_id: &str) {
    if let Ok(mut gens) = state.tab_wv_gen.write() {
        gens.remove(tab_id);
    }
    if let Ok(mut nh) = state.tab_native_history.write() {
        nh.remove(tab_id);
    }
}

fn push_tab_history(state: &Arc<AppState>, tab_id: &str, url: &str) {
    if let Ok(mut pending) = state.history_nav_pending.write() {
        if pending.remove(tab_id) {
            compute_tab_nav_caps(state, tab_id);
            return;
        }
    }
    let entry_gen = if omnibox::is_internal_url(url) {
        0
    } else {
        state
            .tab_wv_gen
            .read()
            .ok()
            .and_then(|m| m.get(tab_id).copied())
            .unwrap_or(0)
    };
    if let Ok(mut map) = state.tab_history.write() {
        let entry = map.entry(tab_id.to_string()).or_insert_with(|| (vec![], 0));
        let same_as_cur = entry
            .0
            .get(entry.1)
            .map(|e| norm_history_url(&e.url) == norm_history_url(url))
            .unwrap_or(false);
        if !same_as_cur {
            if !entry.0.is_empty() && entry.1 + 1 < entry.0.len() {
                entry.0.truncate(entry.1 + 1);
            }
            entry.0.push(TabHistoryEntry {
                url: url.to_string(),
                wv_gen: entry_gen,
            });
            entry.1 = entry.0.len().saturating_sub(1);
        } else if let Some(cur) = entry.0.get_mut(entry.1) {
            cur.wv_gen = entry_gen;
        }
    }
    compute_tab_nav_caps(state, tab_id);
}

fn build_userscript_css_init_script(state: &Arc<AppState>) -> String {
    let entries: Vec<serde_json::Value> = state
        .userscripts_cache
        .read()
        .map(|list| {
            list.iter()
                .filter(|sc| sc.enabled && !sc.css.trim().is_empty())
                .map(|sc| {
                    serde_json::json!({
                        "id": sc.id,
                        "pat": sc.match_pattern,
                        "css": sc.css,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    if entries.is_empty() {
        return String::new();
    }
    let json_entries = serde_json::to_string(&entries).unwrap_or_else(|_| "[]".into());
    format!(
        r#"(function(){{
  if (window.__lumaUsCssDocStart) return;
  window.__lumaUsCssDocStart = true;
  const host = (location.hostname || '').toLowerCase();
  if (/(cloudflare|hcaptcha|recaptcha|arkoselabs|funcaptcha)/.test(host)) return;
  const ITEMS = {items};
  const href = String(location.href || '');
  const globMatch = (pat, txt) => {{
    const p = String(pat || '').trim();
    if (!p || p === '*' || p === '<all_urls>') return true;
    const esc = p.replace(/[.+?^${{}}()|[\]\\]/g, '\\$&').replace(/\*/g, '.*');
    try {{ return new RegExp('^' + esc + '$', 'i').test(txt); }} catch (_) {{ return false; }}
  }};
  const matched = ITEMS.filter((it) => globMatch(it.pat, href));
  if (!matched.length) return;
  const applyAll = () => {{
    const target = document.head || document.documentElement;
    if (!target) return false;
    for (const it of matched) {{
      const sid = '__luma_us_' + it.id;
      if (document.getElementById(sid)) continue;
      const st = document.createElement('style');
      st.id = sid;
      st.textContent = it.css;
      target.appendChild(st);
    }}
    return true;
  }};
  if (!applyAll()) {{
    try {{
      const obs = new MutationObserver(() => {{
        if (applyAll()) obs.disconnect();
      }});
      obs.observe(document, {{ childList: true, subtree: true }});
      document.addEventListener('DOMContentLoaded', () => {{ applyAll(); try {{ obs.disconnect(); }} catch (_) {{}} }}, {{ once: true }});
    }} catch (_) {{
      document.addEventListener('DOMContentLoaded', applyAll, {{ once: true }});
    }}
  }}
}})();"#,
        items = json_entries
    )
}

fn inject_page_scripts(
    wv: &tauri::Webview,
    state: &Arc<AppState>,
    tab_id: &str,
    url_str: &str,
    muted: bool,
) {
    // Never inject scripts/CSS into CAPTCHA challenges, OAuth logins, or extension pages
    if url_str.starts_with("chrome-extension://")
        || crate::shield::is_sensitive_challenge_or_auth_url(url_str)
    {
        return;
    }
    let _ = tab_id;

    if muted {
        let _ = wv.eval(
            "document.querySelectorAll('audio,video').forEach(m => { m.muted = true; });",
        );
    }

    let cached_scripts = state
        .userscripts_cache
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();
    for script in cached_scripts.into_iter().filter(|s| s.enabled) {
            if pattern_matches_url(&script.match_pattern, url_str) {
                if !script.css.trim().is_empty() {
                    let css_json = serde_json::to_string(&script.css).unwrap_or_default();
                    let id_json = serde_json::to_string(&script.id).unwrap_or_default();
                    let inject_css = format!(
                        "(function(){{ try {{ const id='__luma_us_'+{id}; if(document.getElementById(id)) return; const s=document.createElement('style'); s.id=id; s.textContent={css}; (document.head||document.documentElement).appendChild(s); }} catch(_){{}} }})();",
                        id = id_json,
                        css = css_json
                    );
                    let _ = wv.eval(&inject_css);
                }
                if !script.code.trim().is_empty() {
                    let _ = wv.eval(&script.code);
                }
            }
        }
}

fn glob_matches(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_idx, mut match_idx) = (None, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(si) = star_idx {
            pi = si + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

pub fn pattern_matches_url(pattern: &str, url: &str) -> bool {
    let p = pattern.trim();
    if p.is_empty() || p == "*" || p == "<all_urls>" || p == "*://*/*" {
        return true;
    }
    let url_l = url.to_ascii_lowercase();
    let host_l = extract_host(url).unwrap_or_default().to_ascii_lowercase();
    for raw_part in p.split([',', '\n']) {
        let part = raw_part.trim().to_ascii_lowercase();
        if part.is_empty() {
            continue;
        }
        if part == "*" || part == "<all_urls>" || part == "*://*/*" {
            return true;
        }
        if part.contains("://") {
            let normalized = if part.contains("://*.") {
                let apex = part.replacen("://*.", "://", 1);
                if glob_matches(&apex, &url_l) {
                    return true;
                }
                part
            } else {
                part
            };
            if glob_matches(&normalized, &url_l) {
                return true;
            }
        } else if part.contains('*') {
            if glob_matches(&part, &host_l) || glob_matches(&part, &url_l) {
                return true;
            }
        } else if host_l == part || host_l.ends_with(&format!(".{}", part)) || url_l.contains(&part) {
            return true;
        }
    }
    false
}

fn unique_download_path(dir: &std::path::Path, filename: &str) -> PathBuf {
    let candidate = dir.join(filename);
    if !candidate.exists() {
        return candidate;
    }
    let stem = candidate
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("download");
    let ext = candidate
        .extension()
        .and_then(|s| s.to_str())
        .map(|e| format!(".{}", e))
        .unwrap_or_default();

    for i in 1..1000 {
        let next = dir.join(format!("{} ({}){}", stem, i, ext));
        if !next.exists() {
            return next;
        }
    }
    dir.join(format!("{}_{}{}", stem, Utc::now().timestamp(), ext))
}

pub fn activate_tab(app: &AppHandle, state: &Arc<AppState>, tab_id: &str) -> Result<(), String> {
    let now = Utc::now().timestamp();
    let mut tab_copy = None;
    let mut was_sleeping = false;
    {
        let mut tabs = state.tabs.write().map_err(|e| e.to_string())?;
        if let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) {
            t.last_active_ts = now;
            if t.is_sleeping {
                t.is_sleeping = false;
                was_sleeping = true;
                if !omnibox::is_internal_url(&t.url) {
                    t.is_loading = true;
                }
            }
            tab_copy = Some(t.clone());
        }
    }
    let Some(tab) = tab_copy else {
        return Err("Tab not found".into());
    };

    let leaving_fs = state
        .html_fullscreen_tab_id
        .read()
        .ok()
        .and_then(|g| g.clone())
        .map(|fs_id| fs_id != tab_id)
        .unwrap_or(false);
    if leaving_fs {
        exit_html_fullscreen(app, state);
    }

    if let Ok(mut active) = state.active_tab_id.write() {
        *active = Some(tab_id.to_string());
    }

    let was_crashed = state
        .crashed_tabs
        .write()
        .ok()
        .map(|mut s| s.remove(tab_id))
        .unwrap_or(false);
    let _needs_gpu_repaint = state
        .tab_lifecycle
        .write()
        .ok()
        .map(|mut lc| lc.take_needs_gpu_repaint(tab_id))
        .unwrap_or(false);

    if !omnibox::is_internal_url(&tab.url) {
        if was_crashed {
            recreate_tab_webview_for_reload(app, state, &tab.id)?;
            return Ok(());
        }
        if was_sleeping {
            // Guarantee any lingering closing webview is cleared before waking with a fresh generation.
            close_tab_webview_instance(app, state, &tab.id);
        }
        ensure_tab_webview(app, state, &tab.id, &tab.url, tab.is_incognito, tab.zoom)?;
        if let Some(label) = current_webview_label_for_tab(state, tab_id) {
            if let Ok(mut c) = state.last_layout_rects.write() {
                c.remove(&label);
            }
        }
    }

    sync_layout(app, state);
    if omnibox::is_internal_url(&tab.url) {
        focus_chrome_webview(app);
    } else {
        // Post-activation visibility/compositor nudge for hardware-accelerated video tabs (e.g. YouTube)
        let app_n = app.clone();
        let state_n = state.clone();
        let tid_n = tab_id.to_string();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(75)).await;
            let still_active = state_n
                .active_tab_id
                .read()
                .ok()
                .and_then(|g| g.clone())
                .as_deref()
                == Some(tid_n.as_str());
            if !still_active {
                return;
            }
            let overlay_active = state_n
                .insets
                .read()
                .map(|g| g.overlay_active)
                .unwrap_or(false);
            if overlay_active {
                return;
            }
            if let Some(wv) = get_tab_webview(&app_n, &state_n, &tid_n) {
                ensure_tab_webview_visible_on_top(&app_n, &state_n, &tid_n, &wv);
            }
        });
    }
    state.emit_state(app);
    Ok(())
}

pub fn navigate_tab(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
    raw_input: &str,
) -> Result<String, String> {
    let settings = state.settings.read().map(|g| g.clone()).unwrap_or_default();
    let mut resolved = omnibox::resolve_input(raw_input, &settings);
    if settings.safe_browsing_enabled && !omnibox::is_internal_url(&resolved) {
        if let Some(hit) = state.safe_browsing.read().ok().and_then(|sb| sb.check_url(&resolved)) {
            state.total_blocked.fetch_add(1, Ordering::Relaxed);
            resolved = crate::safebrowsing::build_blocked_internal_url(&hit);
        }
    }
    let is_internal = omnibox::is_internal_url(&resolved);
    if !is_internal && !is_allowed_web_navigation_url(&resolved) {
        return Err("Blocked navigation to unsupported or restricted URL scheme".into());
    }

    let incognito;
    let zoom;
    {
        let mut tabs = state.tabs.write().map_err(|e| e.to_string())?;
        let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) else {
            return Err("Tab not found".into());
        };
        t.url = resolved.clone();
        t.is_sleeping = false;
        t.is_loading = !is_internal;
        t.favicon = omnibox::favicon_url_for(&resolved);
        t.title = if is_internal {
            omnibox::internal_page_title(&resolved)
        } else {
            extract_host(&resolved).unwrap_or_else(|| resolved.clone())
        };
        t.last_active_ts = Utc::now().timestamp();
        incognito = t.is_incognito;
        zoom = extract_host(&resolved)
            .and_then(|h| state.storage.get_domain_zoom(&h))
            .unwrap_or(settings.default_zoom);
        t.zoom = zoom;
    }

    push_tab_history(state, tab_id, &resolved);

    if let Ok(mut lc) = state.tab_lifecycle.write() {
        lc.cancel_reload(tab_id);
    }

    if is_internal {
        let was_fs_tab = state
            .html_fullscreen_tab_id
            .read()
            .ok()
            .and_then(|g| g.clone())
            .as_deref()
            == Some(tab_id);
        if was_fs_tab {
            exit_html_fullscreen(app, state);
        }
        close_tab_webview_instance(app, state, tab_id);
        if let Ok(mut pending) = state.history_nav_pending.write() {
            pending.remove(tab_id);
        }
        compute_tab_nav_caps(state, tab_id);
        focus_chrome_webview(app);
    } else {
        if let Some(wv) = get_tab_webview(app, state, tab_id) {
            let parsed = Url::parse(&resolved).map_err(|e| e.to_string())?;
            if wv.navigate(parsed).is_err() {
                close_tab_webview_instance(app, state, tab_id);
                ensure_tab_webview(app, state, tab_id, &resolved, incognito, zoom)?;
            }
        } else {
            ensure_tab_webview(app, state, tab_id, &resolved, incognito, zoom)?;
        }
    }

    sync_layout(app, state);
    state.emit_state_and_persist(app);
    Ok(resolved)
}

pub fn close_tab(app: &AppHandle, state: &Arc<AppState>, tab_id: &str) -> Result<(), String> {
    let was_fs_tab = state
        .html_fullscreen_tab_id
        .read()
        .ok()
        .and_then(|g| g.clone())
        .as_deref()
        == Some(tab_id);
    if was_fs_tab {
        exit_html_fullscreen(app, state);
    }
    close_tab_webview_instance(app, state, tab_id);
    if let Ok(mut hist) = state.tab_history.write() {
        hist.remove(tab_id);
    }
    if let Ok(mut pending) = state.history_nav_pending.write() {
        pending.remove(tab_id);
    }
    if let Ok(mut rec) = state.last_tab_recovery.write() {
        rec.remove(tab_id);
    }
    if let Ok(mut lc) = state.tab_lifecycle.write() {
        lc.remove_tab(tab_id);
    }

    let (removed, next_active) = {
        let mut tabs = state.tabs.write().map_err(|e| e.to_string())?;
        let Some(pos) = tabs.iter().position(|t| t.id == tab_id) else {
            return Ok(());
        };
        let removed = tabs.remove(pos);
        let was_active = state
            .active_tab_id
            .read()
            .ok()
            .and_then(|g| g.clone())
            .as_deref()
            == Some(tab_id);

        let next_active = if tabs.is_empty() {
            None
        } else if was_active {
            let idx = pos.min(tabs.len() - 1);
            Some(tabs[idx].id.clone())
        } else {
            state.active_tab_id.read().ok().and_then(|g| g.clone())
        };
        (removed, next_active)
    };

    if !removed.is_incognito && removed.url != "luma://newtab" {
        if let Ok(mut closed) = state.closed_tabs.write() {
            closed.push(ClosedTab {
                title: removed.title,
                url: removed.url,
                is_pinned: removed.is_pinned,
                group_id: removed.group_id,
                closed_at: Utc::now().timestamp(),
            });
            if closed.len() > 30 {
                closed.remove(0);
            }
        }
    }

    if let Some(next_id) = next_active {
        activate_tab(app, state, &next_id)?;
        state.persist_session();
    } else {
        if let Ok(mut active) = state.active_tab_id.write() {
            *active = None;
        }
        sync_layout(app, state);
        focus_chrome_webview(app);
        state.emit_state_and_persist(app);
    }
    Ok(())
}

pub fn sleep_tab(app: &AppHandle, state: &Arc<AppState>, tab_id: &str) -> Result<(), String> {
    let active_id = state.active_tab_id.read().ok().and_then(|g| g.clone());
    if active_id.as_deref() == Some(tab_id) {
        return Ok(());
    }
    close_tab_webview_instance(app, state, tab_id);
    if let Ok(mut tabs) = state.tabs.write() {
        if let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) {
            if !omnibox::is_internal_url(&t.url) {
                t.is_sleeping = true;
                t.is_loading = false;
            }
        }
    }
    compute_tab_nav_caps(state, tab_id);
    state.emit_state(app);
    Ok(())
}

pub fn sleep_all_background_tabs(app: &AppHandle, state: &Arc<AppState>) -> usize {
    let active_id = state.active_tab_id.read().ok().and_then(|g| g.clone());
    let targets: Vec<String> = state
        .tabs
        .read()
        .map(|tabs| {
            tabs.iter()
                .filter(|t| {
                    active_id.as_deref() != Some(t.id.as_str())
                        && !t.is_pinned
                        && !t.is_sleeping
                        && !omnibox::is_internal_url(&t.url)
                })
                .map(|t| t.id.clone())
                .collect()
        })
        .unwrap_or_default();

    let count = targets.len();
    for tid in targets {
        let _ = sleep_tab(app, state, &tid);
    }
    count
}

pub fn enforce_webview_budget(app: &AppHandle, state: &Arc<AppState>) {
    let max_live = state
        .settings
        .read()
        .map(|s| s.max_active_webviews.max(2))
        .unwrap_or(12);
    let live_count = state.live_webviews.read().map(|g| g.len()).unwrap_or(0);
    if live_count <= max_live {
        return;
    }

    let active_id = state.active_tab_id.read().ok().and_then(|g| g.clone());
    let live_set = state
        .live_webviews
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();

    let mut candidates: Vec<(String, i64)> = state
        .tabs
        .read()
        .map(|tabs| {
            tabs.iter()
                .filter(|t| {
                    live_set.contains(&t.id)
                        && active_id.as_deref() != Some(t.id.as_str())
                        && !t.is_pinned
                })
                .map(|t| (t.id.clone(), t.last_active_ts))
                .collect()
        })
        .unwrap_or_default();

    candidates.sort_by_key(|(_, ts)| *ts);
    let to_sleep = live_count.saturating_sub(max_live);
    for (tid, _) in candidates.into_iter().take(to_sleep) {
        let _ = sleep_tab(app, state, &tid);
    }
}

pub fn run_memory_saver_sweep(app: &AppHandle, state: &Arc<AppState>) {
    let cfg = state.settings.read().map(|g| g.clone()).unwrap_or_default();
    if !cfg.memory_saver_enabled || cfg.memory_saver_minutes == 0 {
        return;
    }
    let cutoff = Utc::now().timestamp() - (cfg.memory_saver_minutes as i64 * 60);
    let active_id = state.active_tab_id.read().ok().and_then(|g| g.clone());
    let live_set = state
        .live_webviews
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();

    let expired: Vec<String> = state
        .tabs
        .read()
        .map(|tabs| {
            tabs.iter()
                .filter(|t| {
                    live_set.contains(&t.id)
                        && active_id.as_deref() != Some(t.id.as_str())
                        && !t.is_pinned
                        && !t.is_sleeping
                        && t.last_active_ts < cutoff
                })
                .map(|t| t.id.clone())
                .collect()
        })
        .unwrap_or_default();

    for tid in expired {
        let _ = sleep_tab(app, state, &tid);
    }
}

pub fn navigate_history_step(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
    delta: isize,
) -> Result<(), String> {
    if delta == 0 {
        return Ok(());
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(wv) = get_tab_webview(app, state, tab_id) {
            let app_c = app.clone();
            let state_c = state.clone();
            let tid_c = tab_id.to_string();
            let dispatch_res = wv.with_webview(move |platform_wv| {
                let mut handled_natively = false;
                unsafe {
                    if let Ok(core_wv) = platform_wv.controller().CoreWebView2() {
                        if delta < 0 {
                            let mut can_back = Default::default();
                            if core_wv.CanGoBack(&mut can_back).is_ok() && can_back.as_bool() {
                                if core_wv.GoBack().is_ok() {
                                    handled_natively = true;
                                }
                            }
                        } else {
                            let mut can_fwd = Default::default();
                            if core_wv.CanGoForward(&mut can_fwd).is_ok() && can_fwd.as_bool() {
                                if core_wv.GoForward().is_ok() {
                                    handled_natively = true;
                                }
                            }
                        }
                    }
                }
                if !handled_natively {
                    let app_bg = app_c.clone();
                    let state_bg = state_c.clone();
                    let tid_bg = tid_c.clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = navigate_tab_history_fallback(&app_bg, &state_bg, &tid_bg, delta);
                    });
                }
            });
            if dispatch_res.is_ok() {
                return Ok(());
            }
        }
    }

    navigate_tab_history_fallback(app, state, tab_id, delta)
}

fn navigate_tab_history_fallback(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
    delta: isize,
) -> Result<(), String> {
    let active_gen = state
        .tab_wv_gen
        .read()
        .ok()
        .and_then(|m| m.get(tab_id).copied());

    let (target_url, target_idx) = {
        let mut map = state.tab_history.write().map_err(|e| e.to_string())?;
        let Some((entries, idx)) = map.get_mut(tab_id) else {
            return Ok(());
        };
        let next_idx_opt = if let Some(gen) = active_gen {
            if delta < 0 {
                (0..*idx).rev().find(|&i| entries[i].wv_gen != gen)
            } else {
                ((*idx + 1)..entries.len()).find(|&i| entries[i].wv_gen != gen)
            }
        } else {
            let next = (*idx as isize) + delta;
            if next < 0 || (next as usize) >= entries.len() {
                None
            } else {
                Some(next as usize)
            }
        };
        let Some(next_idx) = next_idx_opt else {
            drop(map);
            compute_tab_nav_caps(state, tab_id);
            state.emit_state(app);
            return Ok(());
        };
        *idx = next_idx;
        let url = entries[*idx].url.clone();
        let target_is_internal = omnibox::is_internal_url(&url);
        if let Ok(mut tabs) = state.tabs.write() {
            if let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) {
                t.url = url.clone();
                t.is_loading = !target_is_internal;
                t.is_sleeping = false;
                t.title = if target_is_internal {
                    omnibox::internal_page_title(&url)
                } else {
                    extract_host(&url).unwrap_or_else(|| url.clone())
                };
                t.favicon = omnibox::favicon_url_for(&url);
            }
        }
        (url, next_idx)
    };

    if omnibox::is_internal_url(&target_url) {
        let was_fs_tab = state
            .html_fullscreen_tab_id
            .read()
            .ok()
            .and_then(|g| g.clone())
            .as_deref()
            == Some(tab_id);
        if was_fs_tab {
            exit_html_fullscreen(app, state);
        }
        // Destroy the external WebView2 cleanly so YouTube/media audio stops immediately!
        close_tab_webview_instance(app, state, tab_id);
        if let Ok(mut pending) = state.history_nav_pending.write() {
            pending.remove(tab_id);
        }
        compute_tab_nav_caps(state, tab_id);
        focus_chrome_webview(app);
    } else {
        if !is_allowed_web_navigation_url(&target_url) {
            return Err("Blocked history navigation to unsupported URL scheme".into());
        }
        // When stepping BACK across a WebView2 generation boundary (e.g. after waking a sleeping tab),
        // recreate a fresh WebView2 so Chromium's native Back stack doesn't point back to the page we just left.
        let recreate_for_clean_back = delta < 0 && get_tab_webview(app, state, tab_id).is_some();
        if recreate_for_clean_back {
            close_tab_webview_instance(app, state, tab_id);
        }

        if let Ok(mut pending) = state.history_nav_pending.write() {
            pending.insert(tab_id.to_string());
        }

        if let Some(wv) = get_tab_webview(app, state, tab_id) {
            if let Some(gen) = state.tab_wv_gen.read().ok().and_then(|m| m.get(tab_id).copied()) {
                if let Ok(mut map) = state.tab_history.write() {
                    if let Some((entries, _)) = map.get_mut(tab_id) {
                        if let Some(e) = entries.get_mut(target_idx) {
                            e.wv_gen = gen;
                        }
                    }
                }
            }
            let parsed = Url::parse(&target_url).map_err(|e| e.to_string())?;
            wv.navigate(parsed).map_err(|e| e.to_string())?;
            compute_tab_nav_caps(state, tab_id);
        } else {
            let tab = state
                .tabs
                .read()
                .ok()
                .and_then(|tabs| tabs.iter().find(|t| t.id == tab_id).cloned());
            if let Some(t) = tab {
                ensure_tab_webview(app, state, &t.id, &target_url, t.is_incognito, t.zoom)?;
            }
        }
    }

    sync_layout(app, state);
    state.emit_state(app);
    Ok(())
}

pub fn restore_startup_tabs(app: &AppHandle, state: &Arc<AppState>) {
    let cfg = state.settings.read().map(|g| g.clone()).unwrap_or_default();
    match cfg.startup_mode.as_str() {
        "restore" => {
            if let Some(session) = state.storage.load_session() {
                if !session.tabs.is_empty() {
                    if let Ok(mut g) = state.groups.write() {
                        *g = session.groups;
                    }
                    let mut created_ids = Vec::new();
                    for (i, st) in session.tabs.iter().enumerate() {
                        let is_active = i == session.active_index;
                        if is_active {
                            if let Ok(tab) = create_tab(
                                app,
                                state,
                                Some(st.url.clone()),
                                false,
                                true,
                                st.group_id.clone(),
                            ) {
                                if st.is_pinned {
                                    if let Ok(mut tabs) = state.tabs.write() {
                                        if let Some(t) = tabs.iter_mut().find(|t| t.id == tab.id) {
                                            t.is_pinned = true;
                                        }
                                    }
                                }
                                created_ids.push(tab.id);
                            }
                        } else {
                            let tid = Uuid::new_v4().simple().to_string()[..12].to_string();
                            let sleeping = !omnibox::is_internal_url(&st.url);
                            let tab = TabInfo {
                                id: tid.clone(),
                                title: st.title.clone(),
                                url: st.url.clone(),
                                favicon: omnibox::favicon_url_for(&st.url),
                                is_loading: false,
                                is_pinned: st.is_pinned,
                                is_muted: false,
                                is_incognito: false,
                                is_sleeping: sleeping,
                                group_id: st.group_id.clone(),
                                zoom: cfg.default_zoom,
                                can_go_back: false,
                                can_go_forward: false,
                                blocked_count: 0,
                                ext_blocked_count: 0,
                                last_active_ts: Utc::now().timestamp(),
                            };
                            if let Ok(mut tabs) = state.tabs.write() {
                                tabs.push(tab);
                            }
                            if let Ok(mut hist) = state.tab_history.write() {
                                hist.insert(
                                    tid.clone(),
                                    (
                                        vec![TabHistoryEntry {
                                            url: st.url.clone(),
                                            wv_gen: 0,
                                        }],
                                        0,
                                    ),
                                );
                            }
                            created_ids.push(tid);
                        }
                    }
                    if !created_ids.is_empty() {
                        let target_idx = session.active_index.min(created_ids.len() - 1);
                        let _ = activate_tab(app, state, &created_ids[target_idx]);
                        return;
                    }
                }
            }
            // Start cleanly with 0 tabs showing the Luma Home screen
            sync_layout(app, state);
            focus_chrome_webview(app);
            state.emit_state(app);
        }
        "urls" => {
            let urls: Vec<String> = cfg
                .startup_urls
                .into_iter()
                .filter(|u| !u.trim().is_empty() && u.trim() != "luma://newtab")
                .collect();
            if urls.is_empty() {
                sync_layout(app, state);
                focus_chrome_webview(app);
                state.emit_state(app);
            } else {
                for (i, u) in urls.into_iter().enumerate() {
                    let _ = create_tab(app, state, Some(u), false, i == 0, None);
                }
            }
        }
        _ => {
            sync_layout(app, state);
            focus_chrome_webview(app);
            state.emit_state(app);
        }
    }
}


pub fn build_ublock_popup_state(state: &Arc<AppState>, ext_id_opt: Option<&str>) -> UblockPopupState {
    let cfg = state.settings.read().map(|g| g.clone()).unwrap_or_default();
    let snap = state.snapshot();
    let scripts = state
        .userscripts_cache
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();

    let requested_id = ext_id_opt
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .or_else(|| {
            state
                .active_popup_ext_id
                .read()
                .ok()
                .map(|g| g.clone())
                .filter(|s| !s.is_empty())
        });

    let matched_ext = requested_id
        .as_deref()
        .and_then(|eid| scripts.iter().find(|x| x.id == eid))
        .or_else(|| {
            scripts.iter().find(|x| {
                x.id.starts_with("ext-adblock-")
                    || x.name.to_ascii_lowercase().contains("ublock")
            })
        });

    let (ext_id, ext_name, enabled) = match matched_ext {
        Some(sc) => (sc.id.clone(), sc.name.clone(), sc.enabled),
        None => ("ext-adblock-ddkjiahe".into(), "uBlock Origin Lite".into(), false),
    };

    let active_tab = snap
        .active_tab_id
        .as_deref()
        .and_then(|aid| snap.tabs.iter().find(|t| t.id == aid));

    let (tab_id, host, is_internal, blocked_on_page) = match active_tab {
        Some(t) if !omnibox::is_internal_url(&t.url) => (
            Some(t.id.clone()),
            extract_host(&t.url).unwrap_or_default(),
            false,
            t.ext_blocked_count,
        ),
        Some(t) => (Some(t.id.clone()), String::new(), true, 0),
        None => (None, String::new(), true, 0),
    };

    let filter_mode = if is_internal || host.is_empty() {
        2
    } else {
        state.storage.get_ext_site_mode(&ext_id, &host)
    };

    let rules_count = 0usize;

    let is_ubol_ext = ext_id == UBOL_EXT_KEY
        || ext_name.to_ascii_lowercase().contains("ublock origin lite");
    let is_native_webview2 = cfg!(target_os = "windows") && is_ubol_ext && is_native_ubol_installed(state);
    let native_ext_id = if is_native_webview2 {
        state
            .native_ubol_webview_id
            .read()
            .ok()
            .and_then(|g| g.clone())
            .unwrap_or_default()
    } else {
        String::new()
    };
    let native_version = if is_native_webview2 {
        native_ubol_manifest_version(state).unwrap_or_default()
    } else {
        String::new()
    };

    UblockPopupState {
        ext_id,
        ext_name,
        enabled,
        shield_enabled: false,
        tab_id,
        host,
        is_internal,
        filter_mode,
        blocked_on_page: blocked_on_page as u64,
        total_blocked: snap.ext_total_blocked,
        rules_count,
        theme: cfg.theme,
        accent_color: cfg.accent_color,
        is_native_webview2,
        native_ext_id,
        native_version,
    }
}

pub fn emit_ublock_popup_state_if_visible(app: &AppHandle, state: &Arc<AppState>) {
    if let Some(pop) = app.get_webview_window("ext-popup") {
        if pop.is_visible().unwrap_or(false) {
            let st = build_ublock_popup_state(state, None);
            let _ = app.emit_to("ext-popup", "popup:state", &st);
        }
    }
}

pub fn close_ublock_popup(app: &AppHandle, state: &Arc<AppState>) {
    if let Some(pop) = app.get_webview_window("ext-popup") {
        let _ = pop.hide();
    }
    if let Ok(mut last) = state.last_menu_closed.write() {
        *last = Some(("ext-popup".to_string(), std::time::Instant::now()));
    }
}

pub fn open_or_toggle_ublock_popup(
    app: &AppHandle,
    state: &Arc<AppState>,
    ext_id: String,
    anchor_right: f64,
    anchor_bottom: f64,
) -> Result<(), String> {
    crate::menus::close_floating_menu(app, state);
    if let Some(pop) = app.get_webview_window("ext-popup") {
        if pop.is_visible().unwrap_or(false) {
            let _ = pop.hide();
            if let Ok(mut last) = state.last_menu_closed.write() {
                *last = Some(("ext-popup".to_string(), std::time::Instant::now()));
            }
            return Ok(());
        }
    }

    // If clicking the same toolbar icon JUST caused blur -> auto-hide, don't immediately reopen!
    if let Ok(mut last) = state.last_menu_closed.write() {
        if let Some((ref prev_key, ts)) = *last {
            if prev_key == "ext-popup" && ts.elapsed() < std::time::Duration::from_millis(380) {
                *last = None;
                return Ok(());
            }
        }
    }

    if let Ok(mut cur) = state.active_popup_ext_id.write() {
        *cur = ext_id.clone();
    }

    let Some(main_win) = app.get_window("main") else {
        return Err("Main window not found".into());
    };
    let scale = window_scale_factor(&main_win);
    let inner_pos = main_win
        .inner_position()
        .unwrap_or(PhysicalPosition::new(100, 100));
    let inner_size = main_win
        .inner_size()
        .unwrap_or(tauri::PhysicalSize::new(1280, 800));

    let pop_w_log: f64 = 312.0;
    let pop_h_log: f64 = 302.0;
    let pop_w_phys = (pop_w_log * scale).round() as i32;

    let min_x = inner_pos.x + (8.0 * scale).round() as i32;
    let max_x = inner_pos.x + inner_size.width as i32 - pop_w_phys - (8.0 * scale).round() as i32;
    let desired_x = inner_pos.x + (anchor_right * scale).round() as i32 - pop_w_phys;
    let px = desired_x.clamp(min_x, max_x.max(min_x));
    let py = inner_pos.y + ((anchor_bottom + 6.0) * scale).round() as i32;

    let pop = if let Some(existing) = app.get_webview_window("ext-popup") {
        existing
    } else {
        let win = WebviewWindowBuilder::new(
            app,
            "ext-popup",
            WebviewUrl::App("ublock-popup.html".into()),
        )
        .title("uBlock Origin Lite")
        .inner_size(pop_w_log, pop_h_log)
        .decorations(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .shadow(true)
        .visible(false)
        .build()
        .map_err(|e| format!("Failed to create extension popup: {}", e))?;

        let pop_clone = win.clone();
        let state_blur = state.clone();
        win.on_window_event(move |ev| {
            if let WindowEvent::Focused(false) = ev {
                if pop_clone.is_visible().unwrap_or(false) {
                    let _ = pop_clone.hide();
                    if let Ok(mut last) = state_blur.last_menu_closed.write() {
                        *last = Some(("ext-popup".to_string(), std::time::Instant::now()));
                    }
                }
            }
        });
        win
    };

    let _ = pop.set_size(LogicalSize::new(pop_w_log, pop_h_log));
    let _ = pop.set_position(PhysicalPosition::new(px, py));
    if is_native_ubol_installed(state) {
        sync_native_ubol_profile(app, state, false, false, None);
    }
    let st = build_ublock_popup_state(state, Some(&ext_id));
    let _ = app.emit_to("ext-popup", "popup:state", &st);
    let _ = pop.show();
    let _ = pop.set_focus();
    Ok(())
}

/// Recreates a tab's WebView2 cleanly at its current URL so updated per-site filter modes
/// (including turning filtering completely off) apply from document-start immediately.
pub fn recreate_tab_webview_for_reload(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
) -> Result<(), String> {
    let tab_opt = state
        .tabs
        .read()
        .ok()
        .and_then(|tabs| tabs.iter().find(|t| t.id == tab_id).cloned());
    let Some(tab) = tab_opt else {
        return Ok(());
    };
    if omnibox::is_internal_url(&tab.url) {
        return Ok(());
    }
    let was_fs_tab = state
        .html_fullscreen_tab_id
        .read()
        .ok()
        .and_then(|g| g.clone())
        .as_deref()
        == Some(tab_id);
    if was_fs_tab {
        exit_html_fullscreen(app, state);
    }
    close_tab_webview_instance(app, state, tab_id);
    if let Ok(mut tabs) = state.tabs.write() {
        if let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) {
            t.blocked_count = 0;
            t.ext_blocked_count = 0;
            t.is_sleeping = false;
            t.is_loading = true;
        }
    }
    ensure_tab_webview(app, state, &tab.id, &tab.url, tab.is_incognito, tab.zoom)?;
    sync_layout(app, state);
    state.emit_state(app);
    Ok(())
}


pub fn close_omnibox_popup(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("luma-omnibox") {
        if win.is_visible().unwrap_or(false) {
            let _ = win.hide();
        }
    }
}

pub fn show_omnibox_popup(
    app: &AppHandle,
    state: &Arc<AppState>,
    x: f64,
    y: f64,
    width: f64,
    items: serde_json::Value,
    selected_idx: i32,
) -> Result<(), String> {
    let arr_len = items.as_array().map(|a| a.len()).unwrap_or(0);
    if arr_len == 0 {
        close_omnibox_popup(app);
        return Ok(());
    }

    let Some(main_win) = app.get_window("main") else {
        return Ok(());
    };
    let scale = window_scale_factor(&main_win);
    let inner_pos = main_win
        .inner_position()
        .unwrap_or(PhysicalPosition::new(100, 100));
    let inner_size = main_win
        .inner_size()
        .unwrap_or(tauri::PhysicalSize::new(1280, 800));

    let pop_w = width.clamp(320.0, ((inner_size.width as f64) / scale - 24.0).max(320.0));
    let row_h = 46.0;
    let pop_h = ((arr_len as f64) * row_h + 14.0).clamp(60.0, 480.0);

    let px = inner_pos.x + (x * scale).round() as i32;
    let py = inner_pos.y + (y * scale).round() as i32;

    let win = if let Some(existing) = app.get_webview_window("luma-omnibox") {
        existing
    } else {
        WebviewWindowBuilder::new(
            app,
            "luma-omnibox",
            WebviewUrl::App("omnibox-popup.html".into()),
        )
        .title("Omnibox")
        .inner_size(pop_w, pop_h)
        .decorations(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .shadow(true)
        .focused(false)
        .visible(false)
        .build()
            .map_err(|e| format!("Failed to create omnibox popup: {}", e))?
    };

    let cfg = state.settings.read().map(|g| g.clone()).unwrap_or_default();
    let payload = serde_json::json!({
        "theme": cfg.theme,
        "accentColor": cfg.accent_color,
        "items": items,
        "selectedIdx": selected_idx,
    });
    let _ = win.set_size(LogicalSize::new(pop_w, pop_h));
    let _ = win.set_position(PhysicalPosition::new(px, py));
    let _ = app.emit_to("luma-omnibox", "omnibox:data", &payload);
    if !win.is_visible().unwrap_or(false) {
        let _ = win.show();
        // Keep focus on the Chrome omnibox input so typing is uninterrupted!
        focus_chrome_webview(app);
    }
    Ok(())
}


pub fn emit_download_progress_summary(app: &AppHandle, state: &Arc<AppState>) {
    let active_list: Vec<ActiveDownloadInfo> = state
        .active_downloads
        .read()
        .map(|m| m.values().cloned().collect())
        .unwrap_or_default();
    let active_count = active_list.len();
    let total_known: u64 = active_list.iter().map(|d| d.total_bytes).sum();
    let received_known: u64 = active_list
        .iter()
        .filter(|d| d.total_bytes > 0)
        .map(|d| d.received_bytes.min(d.total_bytes))
        .sum();
    let percent: Option<f64> = if active_count == 0 {
        None
    } else if total_known > 0 {
        Some(((received_known as f64 / total_known as f64) * 100.0).clamp(0.0, 99.0))
    } else {
        None
    };
    let _ = app.emit_to(
        "chrome",
        "downloads:progress",
        serde_json::json!({
            "activeCount": active_count,
            "percent": percent,
            "items": active_list,
        }),
    );
}

#[cfg(target_os = "windows")]
std::thread_local! {
    static ACTIVE_WIN_DOWNLOADS: std::cell::RefCell<
        HashMap<String, webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2DownloadOperation>,
    > = std::cell::RefCell::new(HashMap::new());
}

pub fn finalize_active_download(
    app: &AppHandle,
    state: &Arc<AppState>,
    id_hint: Option<&str>,
    url_str: &str,
    path: Option<PathBuf>,
    success: bool,
    bytes_hint: Option<u64>,
) {
    let path_str_opt = path.as_ref().map(|p| p.to_string_lossy().to_string());
    let removed = state.active_downloads.write().ok().and_then(|mut map| {
        let candidate_key = id_hint
            .filter(|id| map.contains_key(*id))
            .map(|id| id.to_string())
            .or_else(|| {
                map.iter()
                    .find(|(_, d)| {
                        path_str_opt
                            .as_deref()
                            .map(|p| !p.is_empty() && d.path.eq_ignore_ascii_case(p))
                            .unwrap_or(false)
                    })
                    .or_else(|| {
                        map.iter()
                            .find(|(_, d)| !url_str.is_empty() && d.url == url_str)
                    })
                    .or_else(|| {
                        let target_name = path
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .and_then(|s| s.to_str());
                        target_name.and_then(|name| {
                            map.iter()
                                .find(|(_, d)| d.filename.eq_ignore_ascii_case(name))
                        })
                    })
                    .map(|(k, _)| k.clone())
            });
        let key = candidate_key?;
        // Ignore synthetic INTERRUPTED/Canceled callbacks while detaching a stuck WebView2 download
        if state
            .rescuing_downloads
            .read()
            .map(|s| s.contains(&key))
            .unwrap_or(false)
        {
            return None;
        }
        map.remove(&key)
    });

    // If already finalized (by StateChanged, DownloadEvent::Finished, or Cancel), avoid duplicate writes/events
    let Some(info) = removed else {
        return;
    };

    #[cfg(target_os = "windows")]
    {
        let id_owned = info.id.clone();
        let _ = app.run_on_main_thread(move || {
            ACTIVE_WIN_DOWNLOADS.with(|m| {
                m.borrow_mut().remove(&id_owned);
            });
        });
    }

    let final_path_buf = path
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from(&info.path));
    let final_path_str = final_path_buf.to_string_lossy().to_string();
    let final_url = if !url_str.is_empty() {
        url_str.to_string()
    } else {
        info.url.clone()
    };
    let filename = final_path_buf
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| info.filename.clone());

    if success && !final_path_str.is_empty() {
        let motw_path = final_path_buf.clone();
        let motw_url = final_url.clone();
        std::thread::spawn(move || {
            crate::safebrowsing::apply_mark_of_the_web(&motw_path, &motw_url);
        });
    }

    let size_bytes = std::fs::metadata(&final_path_buf)
        .ok()
        .map(|m| m.len())
        .filter(|&n| n > 0)
        .or(bytes_hint.filter(|&n| n > 0))
        .unwrap_or_else(|| info.received_bytes.max(info.total_bytes));

    let item = DownloadItem {
        id: info.id,
        filename: filename.clone(),
        url: final_url,
        path: final_path_str,
        status: if success { "completed" } else { "failed" }.into(),
        size_bytes,
        started_at: info.started_at,
        finished_at: Some(Utc::now().timestamp()),
    };
    if !info.incognito {
        let _ = state.storage.upsert_download(&item);
    }

    emit_download_progress_summary(app, state);
    crate::menus::refresh_downloads_menu_if_open(app, state);
    let toast_msg = if success {
        format!("Downloaded {} — click Downloads to open", filename)
    } else {
        format!("Download failed: {}", filename)
    };
    let _ = app.emit_to("chrome", "ui:toast", toast_msg);
    let _ = app.emit_to("chrome", "downloads:updated", &item);
}

#[cfg(target_os = "windows")]
enum WinDownloadProbe {
    NoOp,
    InProgress {
        received: u64,
        total: u64,
    },
    Terminal {
        completed: bool,
        final_path: Option<PathBuf>,
        received: u64,
    },
}

#[cfg(target_os = "windows")]
async fn probe_win_download_op(app: &AppHandle, dl_id: &str) -> WinDownloadProbe {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let id_m = dl_id.to_string();
    if app
        .run_on_main_thread(move || {
            use webview2_com::Microsoft::Web::WebView2::Win32::{
                COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED, COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS,
            };
            use webview2_com::take_pwstr;
            use windows_core::PWSTR;

            let op_opt = ACTIVE_WIN_DOWNLOADS.with(|m| m.borrow().get(&id_m).cloned());
            let Some(op_c) = op_opt else {
                let _ = tx.send(WinDownloadProbe::NoOp);
                return;
            };
            unsafe {
                let mut st = COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
                let mut recv_c: i64 = 0;
                let mut total_c: i64 = 0;
                let _ = op_c.BytesReceived(&mut recv_c);
                let _ = op_c.TotalBytesToReceive(&mut total_c);
                let recv_u = recv_c.max(0) as u64;
                let total_u = total_c.max(0) as u64;

                if op_c.State(&mut st).is_ok() && st != COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
                    ACTIVE_WIN_DOWNLOADS.with(|m| {
                        m.borrow_mut().remove(&id_m);
                    });
                    let mut p_ptr = PWSTR::null();
                    let final_p = if op_c.ResultFilePath(&mut p_ptr).is_ok() {
                        let p_s = take_pwstr(p_ptr);
                        if p_s.is_empty() {
                            None
                        } else {
                            Some(PathBuf::from(p_s))
                        }
                    } else {
                        None
                    };
                    let _ = tx.send(WinDownloadProbe::Terminal {
                        completed: st == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED,
                        final_path: final_p,
                        received: recv_u,
                    });
                } else {
                    let _ = tx.send(WinDownloadProbe::InProgress {
                        received: recv_u,
                        total: total_u,
                    });
                }
            }
        })
        .is_err()
    {
        return WinDownloadProbe::NoOp;
    }

    match tokio::time::timeout(std::time::Duration::from_millis(600), rx).await {
        Ok(Ok(res)) => res,
        _ => WinDownloadProbe::NoOp,
    }
}

#[cfg(target_os = "windows")]
fn make_lumasafe_sibling_path(dest_path: &std::path::Path, dl_id: &str) -> PathBuf {
    let short_id: String = dl_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(8)
        .collect();
    let mut os = dest_path.as_os_str().to_os_string();
    os.push(format!(".lumasafe.{}", if short_id.is_empty() { "tmp" } else { &short_id }));
    PathBuf::from(os)
}

/// Safely detaches a completed file from a WebView2 `ICoreWebView2DownloadOperation` that is
/// stuck in `COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS` (WebView2Feedback #5857 / #2180).
/// Without detaching and canceling the stuck op, Chromium/WebView2 deletes `ResultFilePath`
/// from disk when Luma exits!
#[cfg(target_os = "windows")]
async fn rescue_stuck_win_download(
    app: &AppHandle,
    state: &Arc<AppState>,
    dl_id: &str,
    info: &ActiveDownloadInfo,
    dest_path: &std::path::Path,
    expected_len: u64,
) -> bool {
    if let Ok(mut rescuing) = state.rescuing_downloads.write() {
        if !rescuing.insert(dl_id.to_string()) {
            return false;
        }
    }

    // Re-check native state one last time in case WebView2 finished right before rescue started
    match probe_win_download_op(app, dl_id).await {
        WinDownloadProbe::Terminal {
            completed,
            final_path,
            received,
        } => {
            if let Ok(mut rescuing) = state.rescuing_downloads.write() {
                rescuing.remove(dl_id);
            }
            finalize_active_download(
                app,
                state,
                Some(dl_id),
                &info.url,
                final_path.or_else(|| Some(dest_path.to_path_buf())),
                completed,
                Some(received.max(expected_len)),
            );
            return true;
        }
        WinDownloadProbe::NoOp => {
            if let Ok(mut rescuing) = state.rescuing_downloads.write() {
                rescuing.remove(dl_id);
            }
            finalize_active_download(
                app,
                state,
                Some(dl_id),
                &info.url,
                Some(dest_path.to_path_buf()),
                true,
                Some(expected_len),
            );
            return true;
        }
        WinDownloadProbe::InProgress { .. } => {}
    }

    let safe_path = make_lumasafe_sibling_path(dest_path, dl_id);
    let _ = std::fs::remove_file(&safe_path);

    let dest_clone = dest_path.to_path_buf();
    let safe_clone = safe_path.clone();
    let staged_ok = tokio::task::spawn_blocking(move || {
        // Prefer O(1) atomic rename on NTFS so dest_path is immediately moved out of Chromium's reach
        if std::fs::rename(&dest_clone, &safe_clone).is_ok() {
            return true;
        }
        // Fallback to full copy if WebView2 still holds a handle without FILE_SHARE_DELETE
        match std::fs::copy(&dest_clone, &safe_clone) {
            Ok(copied) if copied >= expected_len && copied > 0 => true,
            _ => {
                let _ = std::fs::remove_file(&safe_clone);
                false
            }
        }
    })
    .await
    .unwrap_or(false);

    if !staged_ok {
        if let Ok(mut rescuing) = state.rescuing_downloads.write() {
            rescuing.remove(dl_id);
        }
        return false;
    }

    // Cancel the stuck WebView2 operation NOW (while our file is safely parked at safe_path)
    // and wait until Chromium finishes its cancel state transition + async DeleteFile cleanup.
    let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel();
    let id_c = dl_id.to_string();
    let _ = app.run_on_main_thread(move || {
        let op_opt = ACTIVE_WIN_DOWNLOADS.with(|m| m.borrow_mut().remove(&id_c));
        if let Some(op) = op_opt {
            unsafe {
                let _ = op.Cancel();
            }
            let _ = cancel_tx.send(true);
        } else {
            let _ = cancel_tx.send(false);
        }
    });
    let _ = tokio::time::timeout(std::time::Duration::from_millis(500), cancel_rx).await;

    // Wait briefly for Chromium's background download file sequence to finish any DeleteFile(dest_path)
    tokio::time::sleep(std::time::Duration::from_millis(320)).await;

    let dest_restore = dest_path.to_path_buf();
    let safe_restore = safe_path.clone();
    let restored_len = tokio::task::spawn_blocking(move || {
        for _ in 0..12 {
            if dest_restore.exists() {
                let _ = std::fs::remove_file(&dest_restore);
            }
            if std::fs::rename(&safe_restore, &dest_restore).is_ok() {
                return std::fs::metadata(&dest_restore)
                    .ok()
                    .map(|m| m.len())
                    .unwrap_or(expected_len);
            }
            std::thread::sleep(std::time::Duration::from_millis(75));
        }
        if std::fs::copy(&safe_restore, &dest_restore).is_ok() {
            let _ = std::fs::remove_file(&safe_restore);
            return std::fs::metadata(&dest_restore)
                .ok()
                .map(|m| m.len())
                .unwrap_or(expected_len);
        }
        expected_len
    })
    .await
    .unwrap_or(expected_len);

    if let Ok(mut rescuing) = state.rescuing_downloads.write() {
        rescuing.remove(dl_id);
    }

    finalize_active_download(
        app,
        state,
        Some(dl_id),
        &info.url,
        Some(dest_path.to_path_buf()),
        true,
        Some(restored_len),
    );
    true
}

/// Synchronous last-chance exit guard (runs on main thread in `WindowEvent::CloseRequested`).
/// Protects any WebView2 download that is 100% written at its final filename yet still stuck
/// in `IN_PROGRESS`, so WebView2's shutdown teardown cannot delete the user's finished file.
#[cfg(not(target_os = "windows"))]
pub fn detach_remaining_win_downloads_on_exit() {}

#[cfg(target_os = "windows")]
pub fn detach_remaining_win_downloads_on_exit() {
    use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
    use webview2_com::take_pwstr;
    use windows_core::PWSTR;

    let ops: Vec<(
        String,
        webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2DownloadOperation,
    )> = ACTIVE_WIN_DOWNLOADS.with(|m| m.borrow_mut().drain().collect());

    let mut restored_pairs: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (dl_id, op) in ops {
        unsafe {
            let mut st = COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
            if op.State(&mut st).is_err() || st != COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
                continue;
            }
            let mut recv: i64 = 0;
            let mut total: i64 = 0;
            let _ = op.BytesReceived(&mut recv);
            let _ = op.TotalBytesToReceive(&mut total);
            let mut p_ptr = PWSTR::null();
            let path_s = if op.ResultFilePath(&mut p_ptr).is_ok() {
                take_pwstr(p_ptr)
            } else {
                String::new()
            };
            if path_s.is_empty() {
                continue;
            }
            let dest = PathBuf::from(&path_s);
            let Ok(meta) = std::fs::metadata(&dest) else {
                continue;
            };
            let len = meta.len();
            let total_u = total.max(0) as u64;
            let recv_u = recv.max(0) as u64;
            let looks_complete =
                meta.is_file() && len > 0 && ((total_u > 0 && len >= total_u) || (total_u == 0 && recv_u > 0 && len == recv_u));
            if !looks_complete {
                continue;
            }
            let safe = make_lumasafe_sibling_path(&dest, &dl_id);
            let _ = std::fs::remove_file(&safe);
            let staged = std::fs::rename(&dest, &safe).is_ok()
                || std::fs::copy(&dest, &safe).map(|n| n >= len).unwrap_or(false);
            if staged {
                let _ = op.Cancel();
                restored_pairs.push((safe, dest));
            }
        }
    }

    if !restored_pairs.is_empty() {
        std::thread::sleep(std::time::Duration::from_millis(280));
        for (safe, dest) in restored_pairs {
            for _ in 0..8 {
                if dest.exists() {
                    let _ = std::fs::remove_file(&dest);
                }
                if std::fs::rename(&safe, &dest).is_ok() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            if safe.exists() && !dest.exists() {
                if std::fs::copy(&safe, &dest).is_ok() {
                    let _ = std::fs::remove_file(&safe);
                }
            }
        }
    }
}

/// Full-lifecycle completion watcher for WebView2 downloads.
/// Always waits for WebView2's native `COMPLETED` state first so Chromium never deletes the file
/// on app exit. If WebView2 gets stuck in `IN_PROGRESS` after writing all bytes (WebView2Feedback
/// #5857 / #2180), atomically detaches the finished file, cancels the stuck op, and restores it.
fn spawn_download_completion_watcher(app: AppHandle, state: Arc<AppState>, dl_id: String) {
    tauri::async_runtime::spawn(async move {
        let mut last_disk_sig: Option<(u64, Option<std::time::SystemTime>)> = None;
        let mut stable_ticks: u32 = 0;
        let mut last_recv_seen: u64 = 0;
        let mut idle_ticks: u32 = 0;

        loop {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;

            let info_opt = state
                .active_downloads
                .read()
                .ok()
                .and_then(|m| m.get(&dl_id).cloned());
            let Some(info) = info_opt else {
                break;
            };

            if state
                .rescuing_downloads
                .read()
                .map(|s| s.contains(&dl_id))
                .unwrap_or(false)
            {
                continue;
            }

            if info.received_bytes != last_recv_seen {
                last_recv_seen = info.received_bytes;
                idle_ticks = 0;
            } else {
                idle_ticks = idle_ticks.saturating_add(1);
            }

            // Inspect destination file stability on disk (without finalizing prematurely!)
            let mut disk_ready: Option<(PathBuf, u64)> = None;
            if !info.path.is_empty() {
                let dest_path = PathBuf::from(&info.path);
                let mut cr_os = dest_path.as_os_str().to_os_string();
                cr_os.push(".crdownload");
                let cr_exists = PathBuf::from(cr_os).exists();

                if !cr_exists {
                    if let Ok(meta) = std::fs::metadata(&dest_path) {
                        if meta.is_file() && meta.len() > 0 {
                            let len = meta.len();
                            let mtime = meta.modified().ok();
                            let sig = (len, mtime);
                            if last_disk_sig == Some(sig) {
                                stable_ticks = stable_ticks.saturating_add(1);
                            } else {
                                last_disk_sig = Some(sig);
                                stable_ticks = 1;
                            }

                            let exact_match = info.total_bytes > 0 && len == info.total_bytes;
                            let reached_and_stable = info.total_bytes > 0
                                && (len >= info.total_bytes || info.received_bytes >= info.total_bytes)
                                && stable_ticks >= 2;
                            let unknown_total_stable = info.total_bytes == 0 && stable_ticks >= 4;

                            if exact_match || reached_and_stable || unknown_total_stable {
                                disk_ready = Some((dest_path, len));
                            }
                        }
                    }
                }
            }

            #[cfg(target_os = "windows")]
            {
                let reached_end = info.total_bytes > 0 && info.received_bytes >= info.total_bytes;
                if disk_ready.is_some() || reached_end || idle_ticks >= 2 {
                    match probe_win_download_op(&app, &dl_id).await {
                        WinDownloadProbe::Terminal {
                            completed,
                            final_path,
                            received,
                        } => {
                            finalize_active_download(
                                &app,
                                &state,
                                Some(&dl_id),
                                &info.url,
                                final_path,
                                completed,
                                Some(received),
                            );
                            break;
                        }
                        WinDownloadProbe::InProgress { received, total } => {
                            let mut changed = false;
                            if let Ok(mut map) = state.active_downloads.write() {
                                if let Some(entry) = map.get_mut(&dl_id) {
                                    if received > entry.received_bytes {
                                        entry.received_bytes = received;
                                        changed = true;
                                    }
                                    if total > 0 && entry.total_bytes != total {
                                        entry.total_bytes = total;
                                        changed = true;
                                    }
                                }
                            }
                            if changed {
                                emit_download_progress_summary(&app, &state);
                                crate::menus::refresh_downloads_menu_if_open(&app, &state);
                            }

                            // Give WebView2 ~3.0s (15 x 200ms) after the final file is stable on disk
                            // to transition to COMPLETED natively (SmartScreen/AV scan). If it is still
                            // stuck in IN_PROGRESS after that, atomically detach & rescue the file so
                            // Chromium cannot delete it when the user closes Luma.
                            if let Some((dest_path, len)) = disk_ready {
                                let total_ok = total == 0 || len >= total;
                                if total_ok && stable_ticks >= 15 {
                                    if rescue_stuck_win_download(
                                        &app,
                                        &state,
                                        &dl_id,
                                        &info,
                                        &dest_path,
                                        len,
                                    )
                                    .await
                                    {
                                        break;
                                    }
                                }
                            }
                        }
                        WinDownloadProbe::NoOp => {
                            // No native WebView2 op is registered; wait ~1.2s of disk stability before finalizing
                            if let Some((dest_path, len)) = disk_ready {
                                if stable_ticks >= 6 {
                                    finalize_active_download(
                                        &app,
                                        &state,
                                        Some(&dl_id),
                                        &info.url,
                                        Some(dest_path),
                                        true,
                                        Some(len),
                                    );
                                    break;
                                }
                            }
                        }
                    }
                }
            }

            #[cfg(not(target_os = "windows"))]
            {
                if let Some((dest_path, len)) = disk_ready {
                    let unlocked = std::fs::OpenOptions::new()
                        .read(true)
                        .write(true)
                        .open(&dest_path)
                        .is_ok();
                    if unlocked || stable_ticks >= 3 {
                        finalize_active_download(
                            &app,
                            &state,
                            Some(&dl_id),
                            &info.url,
                            Some(dest_path),
                            true,
                            Some(len),
                        );
                        break;
                    }
                }
            }
        }
    });
}

#[cfg(target_os = "windows")]
fn attach_native_autofill_settings(wv: &tauri::Webview, incognito: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings4;
    use windows_core::Interface;

    let enabled = !incognito;
    let _ = wv.with_webview(move |platform_wv| {
        unsafe {
            let Ok(core_wv) = platform_wv.controller().CoreWebView2() else {
                return;
            };
            let Ok(settings) = core_wv.Settings() else {
                return;
            };
            if let Ok(settings4) = settings.cast::<ICoreWebView2Settings4>() {
                let _ = settings4.SetIsPasswordAutosaveEnabled(enabled);
                let _ = settings4.SetIsGeneralAutofillEnabled(enabled);
            }
        }
    });
}

#[cfg(not(target_os = "windows"))]
fn attach_native_autofill_settings(_wv: &tauri::Webview, _incognito: bool) {}

#[cfg(target_os = "windows")]
fn attach_native_download_hooks(
    wv: &tauri::Webview,
    app: AppHandle,
    state: Arc<AppState>,
) {
    use std::sync::atomic::AtomicI64;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2DownloadOperation, ICoreWebView2_4,
        COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED, COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS,
    };
    use webview2_com::{
        take_pwstr, BytesReceivedChangedEventHandler, DownloadStartingEventHandler,
        StateChangedEventHandler,
    };
    use windows_core::{Interface, PWSTR};

    let _ = wv.with_webview(move |platform_wv| {
        unsafe {
            let Ok(core_wv) = platform_wv.controller().CoreWebView2() else {
                return;
            };
            let Ok(wv4) = core_wv.cast::<ICoreWebView2_4>() else {
                return;
            };
            let app_outer = app.clone();
            let state_outer = state.clone();
            let handler = DownloadStartingEventHandler::create(Box::new(move |_sender, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let mut is_canceled = Default::default();
                let _ = args.Cancel(&mut is_canceled);
                if is_canceled.as_bool() {
                    return Ok(());
                }
                let Ok(op) = args.DownloadOperation() else {
                    return Ok(());
                };

                let mut path_ptr = PWSTR::null();
                let res_path = if args.ResultFilePath(&mut path_ptr).is_ok() {
                    take_pwstr(path_ptr)
                } else {
                    String::new()
                };
                let mut uri_ptr = PWSTR::null();
                let uri_str = if op.Uri(&mut uri_ptr).is_ok() {
                    take_pwstr(uri_ptr)
                } else {
                    String::new()
                };

                let matched_id = state_outer
                    .active_downloads
                    .read()
                    .ok()
                    .and_then(|map| {
                        map.values()
                            .find(|d| !res_path.is_empty() && d.path.eq_ignore_ascii_case(&res_path))
                            .or_else(|| map.values().find(|d| !uri_str.is_empty() && d.url == uri_str))
                            .or_else(|| map.values().max_by_key(|d| d.started_at))
                            .map(|d| d.id.clone())
                    });

                let Some(dl_id) = matched_id else {
                    return Ok(());
                };

                let mut init_total: i64 = 0;
                let _ = op.TotalBytesToReceive(&mut init_total);
                if let Ok(mut map) = state_outer.active_downloads.write() {
                    if let Some(entry) = map.get_mut(&dl_id) {
                        if !res_path.is_empty() {
                            entry.path = res_path.clone();
                        }
                        if init_total > 0 {
                            entry.total_bytes = init_total as u64;
                        }
                    }
                }
                if init_total > 0 {
                    emit_download_progress_summary(&app_outer, &state_outer);
                    crate::menus::refresh_downloads_menu_if_open(&app_outer, &state_outer);
                }

                ACTIVE_WIN_DOWNLOADS.with(|m| {
                    m.borrow_mut().insert(dl_id.clone(), op.clone());
                });

                let last_emit_ms = Arc::new(AtomicI64::new(0));
                let dl_id_prog = dl_id.clone();
                let app_prog = app_outer.clone();
                let state_prog = state_outer.clone();
                let uri_prog = uri_str.clone();
                let bytes_handler = BytesReceivedChangedEventHandler::create(Box::new(
                    move |op_opt: Option<ICoreWebView2DownloadOperation>, _| {
                        let Some(op_ref) = op_opt else {
                            return Ok(());
                        };
                        let mut cur_st = COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
                        let _ = op_ref.State(&mut cur_st);
                        let mut recv: i64 = 0;
                        let mut total: i64 = 0;
                        let _ = op_ref.BytesReceived(&mut recv);
                        let _ = op_ref.TotalBytesToReceive(&mut total);
                        let recv_u = recv.max(0) as u64;
                        let total_u = total.max(0) as u64;
                        if cur_st != COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
                            ACTIVE_WIN_DOWNLOADS.with(|m| {
                                m.borrow_mut().remove(&dl_id_prog);
                            });
                            let mut p_ptr = PWSTR::null();
                            let final_p = if op_ref.ResultFilePath(&mut p_ptr).is_ok() {
                                let p_s = take_pwstr(p_ptr);
                                if p_s.is_empty() { None } else { Some(PathBuf::from(p_s)) }
                            } else {
                                None
                            };
                            let ok = cur_st == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED;
                            finalize_active_download(
                                &app_prog,
                                &state_prog,
                                Some(&dl_id_prog),
                                &uri_prog,
                                final_p,
                                ok,
                                Some(recv_u),
                            );
                            return Ok(());
                        }
                        let mut still_active = false;
                        if let Ok(mut map) = state_prog.active_downloads.write() {
                            if let Some(entry) = map.get_mut(&dl_id_prog) {
                                entry.received_bytes = recv_u;
                                if total_u > 0 {
                                    entry.total_bytes = total_u;
                                }
                                still_active = true;
                            }
                        }
                        if !still_active {
                            return Ok(());
                        }
                        let reached_end = total_u > 0 && recv_u >= total_u;
                        let now_ms = Utc::now().timestamp_millis();
                        let prev = last_emit_ms.load(Ordering::Relaxed);
                        if now_ms - prev >= 160 || reached_end {
                            last_emit_ms.store(now_ms, Ordering::Relaxed);
                            emit_download_progress_summary(&app_prog, &state_prog);
                            crate::menus::refresh_downloads_menu_if_open(&app_prog, &state_prog);
                        }
                        Ok(())
                    },
                ));
                let mut b_tok = Default::default();
                let _ = op.add_BytesReceivedChanged(&bytes_handler, &mut b_tok);

                let dl_id_st = dl_id.clone();
                let app_st = app_outer.clone();
                let state_st = state_outer.clone();
                let uri_st = uri_str.clone();
                let state_handler = StateChangedEventHandler::create(Box::new(
                    move |op_opt: Option<ICoreWebView2DownloadOperation>, _| {
                        let Some(op_ref) = op_opt else {
                            return Ok(());
                        };
                        let mut st = COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
                        let _ = op_ref.State(&mut st);
                        if st != COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
                            ACTIVE_WIN_DOWNLOADS.with(|m| {
                                m.borrow_mut().remove(&dl_id_st);
                            });
                            let mut recv: i64 = 0;
                            let _ = op_ref.BytesReceived(&mut recv);
                            let mut p_ptr = PWSTR::null();
                            let final_p = if op_ref.ResultFilePath(&mut p_ptr).is_ok() {
                                let p_s = take_pwstr(p_ptr);
                                if p_s.is_empty() { None } else { Some(PathBuf::from(p_s)) }
                            } else {
                                None
                            };
                            let ok = st == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED;
                            finalize_active_download(
                                &app_st,
                                &state_st,
                                Some(&dl_id_st),
                                &uri_st,
                                final_p,
                                ok,
                                Some(recv.max(0) as u64),
                            );
                        }
                        Ok(())
                    },
                ));
                let mut s_tok = Default::default();
                let _ = op.add_StateChanged(&state_handler, &mut s_tok);

                // Handle tiny downloads that already transitioned to COMPLETED before StateChanged attached
                let mut cur_st = COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
                if op.State(&mut cur_st).is_ok() && cur_st != COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
                    ACTIVE_WIN_DOWNLOADS.with(|m| {
                        m.borrow_mut().remove(&dl_id);
                    });
                    let mut recv: i64 = 0;
                    let _ = op.BytesReceived(&mut recv);
                    let mut p_ptr = PWSTR::null();
                    let final_p = if op.ResultFilePath(&mut p_ptr).is_ok() {
                        let p_s = take_pwstr(p_ptr);
                        if p_s.is_empty() { None } else { Some(PathBuf::from(p_s)) }
                    } else {
                        None
                    };
                    let ok = cur_st == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED;
                    finalize_active_download(
                        &app_outer,
                        &state_outer,
                        Some(&dl_id),
                        &uri_str,
                        final_p,
                        ok,
                        Some(recv.max(0) as u64),
                    );
                }

                Ok(())
            }));
            let mut tok = Default::default();
            let _ = wv4.add_DownloadStarting(&handler, &mut tok);
        }
    });
}

#[cfg(not(target_os = "windows"))]
fn attach_native_download_hooks(
    _wv: &tauri::Webview,
    _app: AppHandle,
    _state: Arc<AppState>,
) {
}

pub fn cancel_active_download(app: &AppHandle, state: &Arc<AppState>, id: &str) {
    if state
        .rescuing_downloads
        .read()
        .map(|s| s.contains(id))
        .unwrap_or(false)
    {
        return;
    }
    if let Ok(mut cancels) = state.bg_download_cancels.write() {
        if let Some(flag) = cancels.remove(id) {
            flag.store(true, Ordering::SeqCst);
        }
    }
    let removed = state
        .active_downloads
        .write()
        .ok()
        .and_then(|mut m| m.remove(id));

    #[cfg(target_os = "windows")]
    {
        let id_owned = id.to_string();
        let _ = app.run_on_main_thread(move || {
            ACTIVE_WIN_DOWNLOADS.with(|m| {
                if let Some(op) = m.borrow_mut().remove(&id_owned) {
                    unsafe {
                        let _ = op.Cancel();
                    }
                }
            });
        });
    }

    if let Some(info) = removed {
        let item = DownloadItem {
            id: info.id,
            filename: info.filename.clone(),
            url: info.url,
            path: info.path,
            status: "canceled".into(),
            size_bytes: info.received_bytes,
            started_at: info.started_at,
            finished_at: Some(Utc::now().timestamp()),
        };
        if !info.incognito {
            let _ = state.storage.upsert_download(&item);
        }
        let _ = app.emit_to("chrome", "ui:toast", format!("Canceled download: {}", info.filename));
        let _ = app.emit_to("chrome", "downloads:updated", &item);
    }
    emit_download_progress_summary(app, state);
    crate::menus::refresh_downloads_menu_if_open(app, state);
}

pub fn cancel_all_active_downloads(app: &AppHandle, state: &Arc<AppState>) {
    let ids: Vec<String> = state
        .active_downloads
        .read()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    for id in ids {
        cancel_active_download(app, state, &id);
    }
}

fn trigger_webview_silent_download(
    app: &AppHandle,
    state: &Arc<AppState>,
    url_str: &str,
    filename: &str,
) -> bool {
    let target_tab_id = {
        let active_id = state.active_tab_id.read().ok().and_then(|g| g.clone());
        let tabs = state.tabs.read().map(|g| g.clone()).unwrap_or_default();
        let live = state.live_webviews.read().map(|g| g.clone()).unwrap_or_default();

        active_id
            .as_deref()
            .and_then(|aid| tabs.iter().find(|t| t.id == aid))
            .filter(|t| !t.is_incognito && !omnibox::is_internal_url(&t.url) && live.contains(&t.id))
            .map(|t| t.id.clone())
            .or_else(|| {
                tabs.iter()
                    .find(|t| !t.is_incognito && !omnibox::is_internal_url(&t.url) && live.contains(&t.id))
                    .map(|t| t.id.clone())
            })
    };

    let Some(tid) = target_tab_id else {
        return false;
    };
    let Some(wv) = get_tab_webview(app, state, &tid) else {
        return false;
    };
    let Ok(url_js) = serde_json::to_string(url_str) else {
        return false;
    };
    let Ok(name_js) = serde_json::to_string(filename) else {
        return false;
    };
    let js = format!(
        "(function(){{try{{var a=document.createElement('a');a.href={};a.download={};a.rel='noopener noreferrer';a.style.display='none';document.body.appendChild(a);a.click();setTimeout(function(){{try{{a.remove();}}catch(_){{}}}},250);}}catch(_){{}}}})();",
        url_js, name_js
    );
    wv.eval(&js).is_ok()
}

pub fn redownload_item(
    app: &AppHandle,
    state: &Arc<AppState>,
    item: DownloadItem,
) -> Result<(), String> {
    if state
        .active_downloads
        .read()
        .map(|m| m.contains_key(&item.id))
        .unwrap_or(false)
    {
        return Ok(());
    }

    // Flow download item (luma://flow/<flow_id>): restore directly from Flow cache or Cloudflare Relay
    if let Some(flow_id) = item.url.strip_prefix("luma://flow/") {
        let flow_id = flow_id.to_string();
        let app_c = app.clone();
        let state_c = state.clone();
        let dl_id = item.id.clone();
        let orig_path = item.path.clone();
        let orig_filename = item.filename.clone();
        tauri::async_runtime::spawn(async move {
            let Ok(Some(fitem)) = state_c.storage.get_flow_item_by_id(&flow_id) else {
                let _ = app_c.emit_to("chrome", "ui:toast", "Original Flow file is no longer available".to_string());
                return;
            };
            let base_dir = match std::fs::canonicalize(&state_c.storage.flow_files_dir) {
                Ok(b) => b,
                Err(_) => return,
            };
            let src_path = if let Some(ref fp) = fitem.file_path {
                match std::fs::canonicalize(fp) {
                    Ok(canon) if canon.starts_with(&base_dir) && canon.is_file() => canon,
                    _ => match state_c.flow.download_cloud_file_for_item(&fitem).await {
                        Ok(p) => p,
                        Err(e) => {
                            let _ = app_c.emit_to("chrome", "ui:toast", e);
                            return;
                        }
                    },
                }
            } else {
                match state_c.flow.download_cloud_file_for_item(&fitem).await {
                    Ok(p) => p,
                    Err(e) => {
                        let _ = app_c.emit_to("chrome", "ui:toast", e);
                        return;
                    }
                }
            };

            let cfg = state_c.settings.read().map(|g| g.clone()).unwrap_or_default();
            let dl_dir = if !cfg.download_dir.trim().is_empty() {
                PathBuf::from(&cfg.download_dir)
            } else {
                dirs::download_dir().unwrap_or_else(std::env::temp_dir)
            };
            let _ = tokio::fs::create_dir_all(&dl_dir).await;

            let reuse_orig = !orig_path.is_empty() && !std::path::Path::new(&orig_path).exists() && {
                let p = PathBuf::from(&orig_path);
                match (p.parent().and_then(|par| std::fs::canonicalize(par).ok()), std::fs::canonicalize(&dl_dir).ok()) {
                    (Some(par), Some(root)) => par.starts_with(&root),
                    _ => false,
                }
            };
            let dest = if reuse_orig {
                PathBuf::from(&orig_path)
            } else {
                let safe = crate::flow::sanitize_filename(&orig_filename);
                unique_download_path(&dl_dir, &safe)
            };

            if let Ok(copied) = tokio::fs::copy(&src_path, &dest).await {
                let motw_dest = dest.clone();
                std::thread::spawn(move || {
                    crate::safebrowsing::apply_mark_of_the_web(&motw_dest, "luma-flow://cloud-relay");
                });
                let now = Utc::now().timestamp();
                let updated = DownloadItem {
                    id: dl_id,
                    filename: dest
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&orig_filename)
                        .to_string(),
                    url: item.url.clone(),
                    path: dest.to_string_lossy().to_string(),
                    status: "completed".into(),
                    size_bytes: copied,
                    started_at: now,
                    finished_at: Some(now),
                };
                let _ = state_c.storage.upsert_download(&updated);
                crate::menus::refresh_downloads_menu_if_open(&app_c, &state_c);
                let _ = app_c.emit_to("chrome", "downloads:updated", &updated);
            }
        });
        return Ok(());
    }

    let parsed = Url::parse(item.url.trim()).map_err(|_| "Original download URL is unavailable".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("Cannot redownload from this URL scheme".into());
    }
    let url_str = parsed.to_string();

    let cfg = state.settings.read().map(|g| g.clone()).unwrap_or_default();
    let safe_name = crate::flow::sanitize_filename(if item.filename.trim().is_empty() {
        "download.bin"
    } else {
        &item.filename
    });
    if cfg.safe_browsing_enabled && cfg.block_dangerous_downloads {
        if let Some(reason) = state
            .safe_browsing
            .read()
            .ok()
            .and_then(|sb| sb.check_download(&url_str, &safe_name))
        {
            return Err(reason);
        }
    }

    let mut dl_dir = PathBuf::from(&cfg.download_dir);
    if std::fs::create_dir_all(&dl_dir).is_err() {
        dl_dir = dirs::download_dir().unwrap_or_else(std::env::temp_dir);
        let _ = std::fs::create_dir_all(&dl_dir);
    }

    let reuse_orig = !item.path.is_empty() && !std::path::Path::new(&item.path).exists() && {
        let p = PathBuf::from(&item.path);
        match (
            p.parent().and_then(|par| std::fs::canonicalize(par).ok()),
            std::fs::canonicalize(&dl_dir).ok(),
        ) {
            (Some(par), Some(root)) => par.starts_with(&root),
            _ => false,
        }
    };
    let dest_path = if reuse_orig {
        PathBuf::from(&item.path)
    } else {
        unique_download_path(&dl_dir, &safe_name)
    };
    let filename = dest_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&safe_name)
        .to_string();
    let dest_str = dest_path.to_string_lossy().to_string();

    let dl_id = item.id.clone();
    let now_ts = Utc::now().timestamp();
    let cancel_flag = Arc::new(AtomicBool::new(false));
    if let Ok(mut cancels) = state.bg_download_cancels.write() {
        cancels.insert(dl_id.clone(), cancel_flag.clone());
    }
    if let Ok(mut active) = state.active_downloads.write() {
        active.insert(
            dl_id.clone(),
            ActiveDownloadInfo {
                id: dl_id.clone(),
                filename: filename.clone(),
                url: url_str.clone(),
                path: dest_str.clone(),
                received_bytes: 0,
                total_bytes: 0,
                started_at: now_ts,
                incognito: false,
            },
        );
    }
    let started_item = DownloadItem {
        id: dl_id.clone(),
        filename: filename.clone(),
        url: url_str.clone(),
        path: dest_str,
        status: "downloading".into(),
        size_bytes: 0,
        started_at: now_ts,
        finished_at: None,
    };
    let _ = state.storage.upsert_download(&started_item);
    emit_download_progress_summary(app, state);
    crate::menus::refresh_downloads_menu_if_open(app, state);
    let _ = app.emit_to("chrome", "downloads:updated", &started_item);

    let app_bg = app.clone();
    let state_bg = state.clone();
    tauri::async_runtime::spawn(async move {
        use tokio::io::AsyncWriteExt as _;

        let client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(20))
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36 Edg/134.0.0.0")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        let resp_res = client.get(&url_str).send().await;
        let mut resp = match resp_res {
            Ok(r) => r,
            Err(_) => {
                if !cancel_flag.load(Ordering::SeqCst) {
                    if let Ok(mut cancels) = state_bg.bg_download_cancels.write() {
                        cancels.remove(&dl_id);
                    }
                    finalize_active_download(&app_bg, &state_bg, Some(&dl_id), &url_str, Some(dest_path), false, None);
                }
                return;
            }
        };

        let status_code = resp.status();
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        let lower_name = filename.to_ascii_lowercase();
        let expects_html = lower_name.ends_with(".html") || lower_name.ends_with(".htm");
        let needs_webview_fallback = matches!(status_code.as_u16(), 401 | 403 | 404)
            || (status_code.is_success() && content_type.starts_with("text/html") && !expects_html);

        if needs_webview_fallback {
            if !cancel_flag.load(Ordering::SeqCst)
                && trigger_webview_silent_download(&app_bg, &state_bg, &url_str, &filename)
            {
                if let Ok(mut cancels) = state_bg.bg_download_cancels.write() {
                    cancels.remove(&dl_id);
                }
                if let Ok(mut active) = state_bg.active_downloads.write() {
                    active.remove(&dl_id);
                }
                let _ = state_bg.storage.delete_download(&dl_id);
                emit_download_progress_summary(&app_bg, &state_bg);
                crate::menus::refresh_downloads_menu_if_open(&app_bg, &state_bg);
                return;
            }
            if !status_code.is_success() {
                if !cancel_flag.load(Ordering::SeqCst) {
                    if let Ok(mut cancels) = state_bg.bg_download_cancels.write() {
                        cancels.remove(&dl_id);
                    }
                    finalize_active_download(&app_bg, &state_bg, Some(&dl_id), &url_str, Some(dest_path), false, None);
                }
                return;
            }
        } else if !status_code.is_success() {
            if !cancel_flag.load(Ordering::SeqCst) {
                if let Ok(mut cancels) = state_bg.bg_download_cancels.write() {
                    cancels.remove(&dl_id);
                }
                finalize_active_download(&app_bg, &state_bg, Some(&dl_id), &url_str, Some(dest_path), false, None);
            }
            return;
        }

        let total_bytes = resp.content_length().unwrap_or(0);
        if total_bytes > 0 {
            if let Ok(mut active) = state_bg.active_downloads.write() {
                if let Some(entry) = active.get_mut(&dl_id) {
                    entry.total_bytes = total_bytes;
                }
            }
            emit_download_progress_summary(&app_bg, &state_bg);
            crate::menus::refresh_downloads_menu_if_open(&app_bg, &state_bg);
        }

        let mut part_os = dest_path.as_os_str().to_os_string();
        part_os.push(".lumadownload");
        let part_path = PathBuf::from(part_os);

        let mut file = match tokio::fs::File::create(&part_path).await {
            Ok(f) => f,
            Err(_) => {
                if let Ok(mut cancels) = state_bg.bg_download_cancels.write() {
                    cancels.remove(&dl_id);
                }
                finalize_active_download(&app_bg, &state_bg, Some(&dl_id), &url_str, Some(dest_path), false, None);
                return;
            }
        };

        let mut received: u64 = 0;
        let mut last_emit_ms: i64 = 0;
        let mut failed = false;

        loop {
            if cancel_flag.load(Ordering::SeqCst) {
                drop(file);
                let _ = tokio::fs::remove_file(&part_path).await;
                return;
            }
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    if file.write_all(&chunk).await.is_err() {
                        failed = true;
                        break;
                    }
                    received = received.saturating_add(chunk.len() as u64);
                    let still_active = if let Ok(mut active) = state_bg.active_downloads.write() {
                        if let Some(entry) = active.get_mut(&dl_id) {
                            entry.received_bytes = received;
                            if total_bytes > 0 {
                                entry.total_bytes = total_bytes;
                            }
                            true
                        } else {
                            false
                        }
                    } else {
                        true
                    };
                    if !still_active {
                        // Removed by cancel
                        drop(file);
                        let _ = tokio::fs::remove_file(&part_path).await;
                        return;
                    }
                    let now_ms = Utc::now().timestamp_millis();
                    if now_ms - last_emit_ms >= 160 || (total_bytes > 0 && received >= total_bytes) {
                        last_emit_ms = now_ms;
                        emit_download_progress_summary(&app_bg, &state_bg);
                        crate::menus::refresh_downloads_menu_if_open(&app_bg, &state_bg);
                    }
                }
                Ok(None) => break,
                Err(_) => {
                    failed = true;
                    break;
                }
            }
        }

        if cancel_flag.load(Ordering::SeqCst) {
            drop(file);
            let _ = tokio::fs::remove_file(&part_path).await;
            return;
        }

        if !failed {
            if file.flush().await.is_err() {
                failed = true;
            }
        }
        drop(file);

        if failed {
            let _ = tokio::fs::remove_file(&part_path).await;
            if let Ok(mut cancels) = state_bg.bg_download_cancels.write() {
                cancels.remove(&dl_id);
            }
            finalize_active_download(&app_bg, &state_bg, Some(&dl_id), &url_str, Some(dest_path), false, Some(received));
            return;
        }

        let moved_ok = if tokio::fs::rename(&part_path, &dest_path).await.is_ok() {
            true
        } else if tokio::fs::copy(&part_path, &dest_path).await.is_ok() {
            let _ = tokio::fs::remove_file(&part_path).await;
            true
        } else {
            let _ = tokio::fs::remove_file(&part_path).await;
            false
        };

        if let Ok(mut cancels) = state_bg.bg_download_cancels.write() {
            cancels.remove(&dl_id);
        }
        finalize_active_download(
            &app_bg,
            &state_bg,
            Some(&dl_id),
            &url_str,
            Some(dest_path),
            moved_ok,
            Some(received),
        );
    });

    Ok(())
}

pub fn open_or_redownload_item(
    app: &AppHandle,
    state: &Arc<AppState>,
    download_id: &str,
) -> Result<String, String> {
    let list = state.storage.get_downloads()?;
    let item = list
        .into_iter()
        .find(|d| d.id == download_id)
        .ok_or_else(|| "Download not found".to_string())?;

    if state
        .active_downloads
        .read()
        .map(|m| m.contains_key(&item.id))
        .unwrap_or(false)
    {
        return Ok("already_downloading".into());
    }

    if item.status.to_ascii_lowercase().contains("blocked") {
        return Err("Download was blocked by Safe Browsing".into());
    }

    let file_exists = item.status == "completed"
        && !item.path.is_empty()
        && std::path::Path::new(&item.path).is_file();

    if file_exists {
        crate::commands::open_path_core(state, &item.path, false)?;
        if crate::commands::is_dangerous_executable(std::path::Path::new(&item.path)) {
            return Ok("opened_installer".into());
        }
        return Ok("opened".into());
    }

    // Deleted from disk, canceled, or failed -> redownload immediately from original URL
    redownload_item(app, state, item)?;
    Ok("redownloading".into())
}


pub fn update_cached_normal_window_bounds(app: &AppHandle, state: &Arc<AppState>) {
    let Some(win) = app.get_window("main") else {
        return;
    };
    if win.is_minimized().unwrap_or(false)
        || win.is_maximized().unwrap_or(false)
        || win.is_fullscreen().unwrap_or(false)
    {
        return;
    }
    let Ok(pos) = win.outer_position() else {
        return;
    };
    let Ok(size) = win.inner_size() else {
        return;
    };
    if size.width < 400 || size.height < 300 {
        return;
    }
    let monitor_name = win
        .current_monitor()
        .ok()
        .flatten()
        .and_then(|m| m.name().cloned());
    if let Ok(mut guard) = state.last_normal_window_bounds.write() {
        *guard = Some(crate::storage::SavedWindowBounds {
            x: pos.x,
            y: pos.y,
            width: size.width,
            height: size.height,
            maximized: false,
            monitor_name,
        });
    }
}

pub fn save_current_window_bounds(app: &AppHandle, state: &Arc<AppState>) {
    let Some(win) = app.get_window("main") else {
        return;
    };
    if win.is_minimized().unwrap_or(false) || win.is_fullscreen().unwrap_or(false) {
        return;
    }
    let is_max = win.is_maximized().unwrap_or(false);
    let cur_mon = win.current_monitor().ok().flatten();
    let cur_mon_name = cur_mon.as_ref().and_then(|m| m.name().cloned());

    let bounds = if !is_max {
        let Ok(pos) = win.outer_position() else {
            return;
        };
        let Ok(size) = win.inner_size() else {
            return;
        };
        if size.width < 400 || size.height < 300 {
            return;
        }
        crate::storage::SavedWindowBounds {
            x: pos.x,
            y: pos.y,
            width: size.width,
            height: size.height,
            maximized: false,
            monitor_name: cur_mon_name,
        }
    } else {
        let cached = state
            .last_normal_window_bounds
            .read()
            .ok()
            .and_then(|g| g.clone());

        let cached_on_cur_mon = cached.as_ref().filter(|b| {
            let Some(ref mon) = cur_mon else {
                return true;
            };
            let mp = mon.position();
            let ms = mon.size();
            let cx = b.x as i64 + (b.width as i64 / 2);
            let cy = b.y as i64 + 40;
            cx >= mp.x as i64
                && cx < mp.x as i64 + ms.width as i64
                && cy >= mp.y as i64
                && cy < mp.y as i64 + ms.height as i64
        });

        if let Some(b) = cached_on_cur_mon {
            crate::storage::SavedWindowBounds {
                x: b.x,
                y: b.y,
                width: b.width,
                height: b.height,
                maximized: true,
                monitor_name: cur_mon_name.or_else(|| b.monitor_name.clone()),
            }
        } else if let Some(ref mon) = cur_mon {
            let mp = mon.position();
            let ms = mon.size();
            let sf = mon.scale_factor().max(0.5);
            let w = ((1340.0 * sf).round() as u32)
                .min((ms.width as f64 * 0.85) as u32)
                .max(760);
            let h = ((860.0 * sf).round() as u32)
                .min((ms.height as f64 * 0.85) as u32)
                .max(500);
            let x = mp.x + ((ms.width.saturating_sub(w)) / 2) as i32;
            let y = mp.y + ((ms.height.saturating_sub(h)) / 2) as i32;
            crate::storage::SavedWindowBounds {
                x,
                y,
                width: w,
                height: h,
                maximized: true,
                monitor_name: cur_mon_name,
            }
        } else {
            return;
        }
    };

    let _ = state.storage.save_window_bounds(&bounds);
}


pub const UBOL_CHROME_ID: &str = "ddkjiahejlhfcafbddmgiahcphecmpfh";
pub const UBOL_EXT_KEY: &str = "ext-adblock-ddkjiahe";

pub fn native_extensions_root(state: &Arc<AppState>) -> PathBuf {
    state.storage.data_dir.join("native-extensions")
}

pub fn native_ubol_dir(state: &Arc<AppState>) -> PathBuf {
    native_extensions_root(state).join("ubol")
}

pub fn is_native_ubol_installed(state: &Arc<AppState>) -> bool {
    native_ubol_dir(state).join("manifest.json").is_file()
}

pub fn native_ubol_manifest_version(state: &Arc<AppState>) -> Option<String> {
    let raw = std::fs::read_to_string(native_ubol_dir(state).join("manifest.json")).ok()?;
    let val: serde_json::Value = serde_json::from_str(&raw).ok()?;
    val.get("version")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn is_ubol_enabled_in_luma(state: &Arc<AppState>) -> bool {
    state
        .userscripts_cache
        .read()
        .ok()
        .map(|list| {
            list.iter().any(|sc| {
                sc.enabled
                    && (sc.id == UBOL_EXT_KEY
                        || sc.name.to_ascii_lowercase().contains("ublock origin lite"))
            })
        })
        .unwrap_or(false)
}

pub fn is_native_ubol_active(state: &Arc<AppState>) -> bool {
    cfg!(target_os = "windows") && is_native_ubol_installed(state) && is_ubol_enabled_in_luma(state)
}

fn remember_native_ubol_runtime_id(app: &AppHandle, state: &Arc<AppState>, id: &str) {
    let trimmed = id.trim();
    if trimmed.len() != 32 || !trimmed.bytes().all(|b| b.is_ascii_lowercase()) {
        return;
    }
    let changed = if let Ok(mut guard) = state.native_ubol_webview_id.write() {
        let prev = guard.as_deref();
        if prev != Some(trimmed) {
            *guard = Some(trimmed.to_string());
            true
        } else {
            false
        }
    } else {
        false
    };
    if changed {
        let root = native_extensions_root(state);
        let _ = std::fs::create_dir_all(&root);
        let _ = std::fs::write(root.join("ubol_runtime_id.txt"), trimmed);
        emit_ublock_popup_state_if_visible(app, state);
    }
}

pub fn sync_native_ubol_profile(
    app: &AppHandle,
    state: &Arc<AppState>,
    remove_ext: bool,
    force_reinstall: bool,
    reload_tab_id: Option<String>,
) -> bool {
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, state, remove_ext, force_reinstall, reload_tab_id);
        return false;
    }

    #[cfg(target_os = "windows")]
    {
        // All non-incognito webviews share `<data_dir>/web-profile`, so syncing on any
        // single live non-incognito webview updates the profile for every tab.
        let non_incog_tab_wv = state
            .tabs
            .read()
            .ok()
            .and_then(|tabs| {
                tabs.iter()
                    .filter(|t| !t.is_incognito)
                    .find_map(|t| get_tab_webview(app, state, &t.id))
            })
            .or_else(|| app.get_webview("panel-gemini"));

        if let Some(wv) = non_incog_tab_wv {
            sync_native_ubol_on_webview(
                &wv,
                app.clone(),
                state.clone(),
                remove_ext,
                force_reinstall,
                reload_tab_id,
            );
            true
        } else {
            false
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn sync_native_ubol_on_webview(
    _wv: &tauri::Webview,
    _app: AppHandle,
    _state: Arc<AppState>,
    _remove_ext: bool,
    _force_reinstall: bool,
    _reload_tab_id: Option<String>,
) {
}

#[cfg(target_os = "windows")]
unsafe fn add_fresh_native_ubol(
    p7: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Profile7,
    dir: &std::path::Path,
    app_a: AppHandle,
    state_a: Arc<AppState>,
    want_on: bool,
    reload_tid: Option<String>,
) {
    use std::os::windows::ffi::OsStrExt;
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2BrowserExtension;
    use webview2_com::{
        take_pwstr, BrowserExtensionEnableCompletedHandler,
        ProfileAddBrowserExtensionCompletedHandler,
    };
    use windows_core::{PCWSTR, PWSTR};

    let wide: Vec<u16> = dir
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let add_handler = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(
        move |_res, ext_opt: Option<ICoreWebView2BrowserExtension>| {
            unsafe {
                if let Some(ext) = ext_opt {
                    let mut id_ptr = PWSTR::null();
                    if ext.Id(&mut id_ptr).is_ok() {
                        let ext_id = take_pwstr(id_ptr);
                        remember_native_ubol_runtime_id(&app_a, &state_a, &ext_id);
                    }
                    if !want_on {
                        let app_e = app_a.clone();
                        let state_e = state_a.clone();
                        let tid_e = reload_tid.clone();
                        let en_h = BrowserExtensionEnableCompletedHandler::create(Box::new(
                            move |_| {
                                if let Some(tid) = tid_e {
                                    let _ =
                                        recreate_tab_webview_for_reload(&app_e, &state_e, &tid);
                                }
                                Ok(())
                            },
                        ));
                        let _ = ext.Enable(false, &en_h);
                    } else if let Some(tid) = reload_tid {
                        let _ = recreate_tab_webview_for_reload(&app_a, &state_a, &tid);
                    }
                }
            }
            Ok(())
        },
    ));
    let _ = p7.AddBrowserExtension(PCWSTR::from_raw(wide.as_ptr()), &add_handler);
}

#[cfg(target_os = "windows")]
pub fn sync_native_ubol_on_webview(
    wv: &tauri::Webview,
    app: AppHandle,
    state: Arc<AppState>,
    remove_ext: bool,
    force_reinstall: bool,
    reload_tab_id: Option<String>,
) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2BrowserExtension, ICoreWebView2BrowserExtensionList, ICoreWebView2Profile7,
        ICoreWebView2_13,
    };
    use webview2_com::{
        take_pwstr, BrowserExtensionEnableCompletedHandler, BrowserExtensionRemoveCompletedHandler,
        ProfileGetBrowserExtensionsCompletedHandler,
    };
    use windows_core::{Interface, PWSTR};

    let ext_dir = native_ubol_dir(&state);
    let has_files = ext_dir.join("manifest.json").is_file();
    if !has_files && !remove_ext {
        return;
    }
    let want_enabled = is_ubol_enabled_in_luma(&state);

    let _ = wv.with_webview(move |platform_wv| {
        unsafe {
            let Ok(core_wv) = platform_wv.controller().CoreWebView2() else {
                return;
            };
            let Ok(wv13) = core_wv.cast::<ICoreWebView2_13>() else {
                return;
            };
            let Ok(profile) = wv13.Profile() else {
                return;
            };
            let Ok(profile7) = profile.cast::<ICoreWebView2Profile7>() else {
                return;
            };

            let profile_for_cb = profile7.clone();
            let app_cb = app.clone();
            let state_cb = state.clone();
            let dir_cb = ext_dir.clone();
            let reload_cb = reload_tab_id.clone();

            let get_handler = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(
                move |_res, list_opt: Option<ICoreWebView2BrowserExtensionList>| {
                    unsafe {
                        let mut matched: Option<ICoreWebView2BrowserExtension> = None;
                        if let Some(list) = list_opt {
                            let mut count: u32 = 0;
                            if list.Count(&mut count).is_ok() {
                                for i in 0..count {
                                    let Ok(ext) = list.GetValueAtIndex(i) else {
                                        continue;
                                    };
                                    let mut id_ptr = PWSTR::null();
                                    let ext_id = if ext.Id(&mut id_ptr).is_ok() {
                                        take_pwstr(id_ptr)
                                    } else {
                                        String::new()
                                    };
                                    let mut name_ptr = PWSTR::null();
                                    let ext_name = if ext.Name(&mut name_ptr).is_ok() {
                                        take_pwstr(name_ptr)
                                    } else {
                                        String::new()
                                    };
                                    let nl = ext_name.to_ascii_lowercase();
                                    if nl.contains("ublock") || ext_id == UBOL_CHROME_ID {
                                        remember_native_ubol_runtime_id(
                                            &app_cb, &state_cb, &ext_id,
                                        );
                                        matched = Some(ext);
                                        break;
                                    }
                                }
                            }
                        }

                        if remove_ext {
                            if let Some(ext) = matched {
                                let app_r = app_cb.clone();
                                let state_r = state_cb.clone();
                                let tid_r = reload_cb.clone();
                                let rm_h = BrowserExtensionRemoveCompletedHandler::create(Box::new(
                                    move |_| {
                                        if let Ok(mut g) = state_r.native_ubol_webview_id.write() {
                                            *g = None;
                                        }
                                        emit_ublock_popup_state_if_visible(&app_r, &state_r);
                                        if let Some(tid) = tid_r {
                                            let _ = recreate_tab_webview_for_reload(
                                                &app_r, &state_r, &tid,
                                            );
                                        }
                                        Ok(())
                                    },
                                ));
                                let _ = ext.Remove(&rm_h);
                            }
                            return Ok(());
                        }

                        if force_reinstall {
                            if let Some(ext) = matched {
                                let p7_r = profile_for_cb.clone();
                                let dir_r = dir_cb.clone();
                                let app_r = app_cb.clone();
                                let state_r = state_cb.clone();
                                let tid_r = reload_cb.clone();
                                let rm_h = BrowserExtensionRemoveCompletedHandler::create(Box::new(
                                    move |_| {
                                        unsafe {
                                            if dir_r.join("manifest.json").is_file() {
                                                add_fresh_native_ubol(
                                                    &p7_r,
                                                    &dir_r,
                                                    app_r,
                                                    state_r,
                                                    want_enabled,
                                                    tid_r,
                                                );
                                            }
                                        }
                                        Ok(())
                                    },
                                ));
                                let _ = ext.Remove(&rm_h);
                            } else if has_files {
                                add_fresh_native_ubol(
                                    &profile_for_cb,
                                    &dir_cb,
                                    app_cb.clone(),
                                    state_cb.clone(),
                                    want_enabled,
                                    reload_cb.clone(),
                                );
                            }
                            return Ok(());
                        }

                        if let Some(ext) = matched {
                            let mut cur_en = Default::default();
                            let cur_bool = ext.IsEnabled(&mut cur_en).is_ok() && cur_en.as_bool();
                            if cur_bool != want_enabled {
                                let app_e = app_cb.clone();
                                let state_e = state_cb.clone();
                                let tid_e = reload_cb.clone();
                                let en_h = BrowserExtensionEnableCompletedHandler::create(Box::new(
                                    move |_| {
                                        emit_ublock_popup_state_if_visible(&app_e, &state_e);
                                        if let Some(tid) = tid_e {
                                            let _ = recreate_tab_webview_for_reload(
                                                &app_e, &state_e, &tid,
                                            );
                                        }
                                        Ok(())
                                    },
                                ));
                                let _ = ext.Enable(want_enabled, &en_h);
                            } else if let Some(tid) = reload_cb.clone() {
                                let _ = recreate_tab_webview_for_reload(&app_cb, &state_cb, &tid);
                            }
                        } else if has_files {
                            add_fresh_native_ubol(
                                &profile_for_cb,
                                &dir_cb,
                                app_cb.clone(),
                                state_cb.clone(),
                                want_enabled,
                                reload_cb.clone(),
                            );
                        }
                    }
                    Ok(())
                },
            ));

            let _ = profile7.GetBrowserExtensions(&get_handler);
        }
    });
}


pub fn handle_tab_html_fullscreen(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
    entering: bool,
) {
    if entering {
        let is_active = state
            .active_tab_id
            .read()
            .ok()
            .and_then(|g| g.clone())
            .as_deref()
            == Some(tab_id);
        if !is_active {
            return;
        }
        let already_this_tab = state
            .html_fullscreen_tab_id
            .read()
            .ok()
            .and_then(|g| g.clone())
            .as_deref()
            == Some(tab_id);
        if !already_this_tab {
            let was_none = state
                .html_fullscreen_tab_id
                .read()
                .ok()
                .map(|g| g.is_none())
                .unwrap_or(true);
            if was_none {
                let already_win_fs = app
                    .get_window("main")
                    .and_then(|w| w.is_fullscreen().ok())
                    .unwrap_or(false);
                state
                    .html_fullscreen_prev_win_fs
                    .store(already_win_fs, Ordering::SeqCst);
            }
            if let Ok(mut g) = state.html_fullscreen_tab_id.write() {
                *g = Some(tab_id.to_string());
            }
        }

        close_omnibox_popup(app);
        close_ublock_popup(app, state);
        crate::menus::close_floating_menu(app, state);
        if let Some(sheet) = app.get_window("gemini-sheet") {
            let _ = sheet.hide();
        }
        if let Some(win) = app.get_window("main") {
            if !win.is_fullscreen().unwrap_or(false) {
                let _ = win.set_fullscreen(true);
            }
        }
        if let Ok(mut cache) = state.last_layout_rects.write() {
            cache.clear();
        }
        sync_layout(app, state);

        // Re-apply full-monitor bounds after Windows finishes borderless fullscreen transition
        let app_s = app.clone();
        let state_s = state.clone();
        let tid_s = tab_id.to_string();
        tauri::async_runtime::spawn(async move {
            for delay_ms in [45u64, 150u64, 320u64] {
                tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                let still_fs = state_s
                    .html_fullscreen_tab_id
                    .read()
                    .ok()
                    .and_then(|g| g.clone())
                    .as_deref()
                    == Some(tid_s.as_str());
                if !still_fs {
                    break;
                }
                if let Ok(mut cache) = state_s.last_layout_rects.write() {
                    cache.clear();
                }
                sync_layout(&app_s, &state_s);
            }
        });
    } else {
        let is_this_tab = state
            .html_fullscreen_tab_id
            .read()
            .ok()
            .and_then(|g| g.clone())
            .as_deref()
            == Some(tab_id);
        if is_this_tab {
            exit_html_fullscreen(app, state);
        }
    }
}

pub fn exit_html_fullscreen(app: &AppHandle, state: &Arc<AppState>) {
    let had_fs = if let Ok(mut g) = state.html_fullscreen_tab_id.write() {
        g.take().is_some()
    } else {
        false
    };
    if !had_fs {
        return;
    }

    let keep_win_fs = state
        .html_fullscreen_prev_win_fs
        .swap(false, Ordering::SeqCst);
    if !keep_win_fs {
        if let Some(win) = app.get_window("main") {
            if win.is_fullscreen().unwrap_or(false) {
                let _ = win.set_fullscreen(false);
            }
        }
    }
    if let Ok(mut cache) = state.last_layout_rects.write() {
        cache.clear();
    }
    sync_layout(app, state);

    let app_s = app.clone();
    let state_s = state.clone();
    tauri::async_runtime::spawn(async move {
        for delay_ms in [50u64, 180u64] {
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
            let reentered = state_s
                .html_fullscreen_tab_id
                .read()
                .ok()
                .map(|g| g.is_some())
                .unwrap_or(false);
            if reentered {
                break;
            }
            if let Ok(mut cache) = state_s.last_layout_rects.write() {
                cache.clear();
            }
            sync_layout(&app_s, &state_s);
        }
    });
}

#[cfg(not(target_os = "windows"))]
fn attach_native_fullscreen_hooks(
    _wv: &tauri::Webview,
    _app: AppHandle,
    _state: Arc<AppState>,
    _tab_id: String,
) {
}

#[cfg(target_os = "windows")]
fn attach_native_fullscreen_hooks(
    wv: &tauri::Webview,
    app: AppHandle,
    state: Arc<AppState>,
    tab_id: String,
) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
    use webview2_com::ContainsFullScreenElementChangedEventHandler;

    let _ = wv.with_webview(move |platform_wv| {
        unsafe {
            let Ok(core_wv) = platform_wv.controller().CoreWebView2() else {
                return;
            };
            let app_c = app.clone();
            let state_c = state.clone();
            let tid_c = tab_id.clone();
            let handler = ContainsFullScreenElementChangedEventHandler::create(Box::new(
                move |sender_opt: Option<ICoreWebView2>, _args| {
                    let mut contains_fs = Default::default();
                    if let Some(sender) = sender_opt {
                        unsafe {
                            let _ = sender.ContainsFullScreenElement(&mut contains_fs);
                        }
                    }
                    let entering = contains_fs.as_bool();
                    let app_bg = app_c.clone();
                    let state_bg = state_c.clone();
                    let tid_bg = tid_c.clone();
                    tauri::async_runtime::spawn(async move {
                        handle_tab_html_fullscreen(&app_bg, &state_bg, &tid_bg, entering);
                    });
                    Ok(())
                },
            ));
            let mut token: i64 = 0;
            let _ = core_wv.add_ContainsFullScreenElementChanged(&handler, &mut token);
        }
    });
}


pub fn recover_dead_tab_webview(app: &AppHandle, state: &Arc<AppState>, tab_id: &str) {
    let now = std::time::Instant::now();
    if let Ok(mut rec) = state.last_tab_recovery.write() {
        if let Some(prev) = rec.get(tab_id) {
            if now.duration_since(*prev).as_secs() < 3 {
                return;
            }
        }
        rec.insert(tab_id.to_string(), now);
    }
    let _ = recreate_tab_webview_for_reload(app, state, tab_id);
}

#[cfg(target_os = "windows")]
#[link(name = "user32")]
extern "system" {
    fn ShowWindow(hwnd: *mut std::ffi::c_void, cmd_show: i32) -> i32;
    fn SetWindowPos(
        hwnd: *mut std::ffi::c_void,
        hwnd_insert_after: *mut std::ffi::c_void,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> i32;
    fn RedrawWindow(
        hwnd: *mut std::ffi::c_void,
        lprc_update: *const std::ffi::c_void,
        hrgn_update: *mut std::ffi::c_void,
        flags: u32,
    ) -> i32;
}

#[cfg(not(target_os = "windows"))]
fn send_chrome_webview_to_bottom(_wv: &tauri::Webview) {}

#[cfg(target_os = "windows")]
fn send_chrome_webview_to_bottom(wv: &tauri::Webview) {
    const HWND_BOTTOM: *mut std::ffi::c_void = 1usize as *mut std::ffi::c_void;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOACTIVATE: u32 = 0x0010;

    let _ = wv.with_webview(move |platform_wv| {
        unsafe {
            let controller = platform_wv.controller();
            let mut hwnd = Default::default();
            if controller.ParentWindow(&mut hwnd).is_ok() {
                let raw_hwnd: *mut std::ffi::c_void = std::mem::transmute_copy(&hwnd);
                if !raw_hwnd.is_null() {
                    let _ = SetWindowPos(
                        raw_hwnd,
                        HWND_BOTTOM,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
        }
    });
}

#[cfg(not(target_os = "windows"))]
fn ensure_tab_webview_visible_on_top(
    _app: &AppHandle,
    _state: &Arc<AppState>,
    _tab_id: &str,
    _wv: &tauri::Webview,
) {
}

#[cfg(target_os = "windows")]
fn ensure_tab_webview_visible_on_top(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
    wv: &tauri::Webview,
) {
    const SW_SHOW: i32 = 5;
    const HWND_TOP: *mut std::ffi::c_void = 0usize as *mut std::ffi::c_void;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_SHOWWINDOW: u32 = 0x0040;
    const RDW_INVALIDATE: u32 = 0x0001;
    const RDW_ALLCHILDREN: u32 = 0x0080;

    let app_c = app.clone();
    let state_c = state.clone();
    let tid_c = tab_id.to_string();
    let _ = wv.with_webview(move |platform_wv| {
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
        use windows_core::Interface;

        unsafe {
            let controller = platform_wv.controller();
            let core_res = controller.CoreWebView2();
            let vis_ok = controller.SetIsVisible(true).is_ok();
            let proc_ok = match &core_res {
                Ok(core_wv) => {
                    if let Ok(wv3) = core_wv.cast::<ICoreWebView2_3>() {
                        let mut is_suspended = Default::default();
                        if wv3.IsSuspended(&mut is_suspended).is_ok() && is_suspended.as_bool() {
                            let _ = wv3.Resume();
                        }
                    }
                    let mut pid: u32 = 0;
                    core_wv.BrowserProcessId(&mut pid).is_ok() && pid != 0
                }
                Err(_) => false,
            };
            if !proc_ok || !vis_ok {
                let app_bg = app_c.clone();
                let state_bg = state_c.clone();
                let tid_bg = tid_c.clone();
                tauri::async_runtime::spawn(async move {
                    recover_dead_tab_webview(&app_bg, &state_bg, &tid_bg);
                });
                return;
            }
            let mut hwnd = Default::default();
            if controller.ParentWindow(&mut hwnd).is_ok() {
                let raw_hwnd: *mut std::ffi::c_void = std::mem::transmute_copy(&hwnd);
                if !raw_hwnd.is_null() {
                    let _ = ShowWindow(raw_hwnd, SW_SHOW);
                    let _ = SetWindowPos(
                        raw_hwnd,
                        HWND_TOP,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                    let _ = RedrawWindow(
                        raw_hwnd,
                        std::ptr::null(),
                        std::ptr::null_mut(),
                        RDW_INVALIDATE | RDW_ALLCHILDREN,
                    );
                }
            }
            let _ = controller.NotifyParentWindowPositionChanged();
        }
    });
}

pub fn reload_or_recover_tab_webview(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
    wv: &tauri::Webview,
    attempt_id: u64,
) {
    if let Ok(mut live) = state.live_webviews.write() {
        live.insert(tab_id.to_string());
    }
    if let Some(label) = current_webview_label_for_tab(state, tab_id) {
        if let Ok(mut c) = state.last_layout_rects.write() {
            c.remove(&label);
        }
    }
    sync_layout(app, state);

    // Watchdog: if the reload never even starts loading (e.g., silent zombie/suspended/dead
    // renderer where ICoreWebView2::Reload() returns S_OK and no-ops), recreate the WebView cleanly.
    {
        let app_w = app.clone();
        let state_w = state.clone();
        let tid_w = tab_id.to_string();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(2200)).await;
            let current_wv_gen = state_w
                .tab_wv_gen
                .read()
                .ok()
                .and_then(|m| m.get(&tid_w).copied());
            let (tab_exists, is_still_loading) = state_w
                .tabs
                .read()
                .ok()
                .and_then(|tabs| {
                    tabs.iter()
                        .find(|t| t.id == tid_w)
                        .map(|t| (true, t.is_loading))
                })
                .unwrap_or((false, false));
            let should_recover = state_w
                .tab_lifecycle
                .write()
                .ok()
                .map(|mut lc| {
                    lc.should_recover_on_watchdog(
                        &tid_w,
                        attempt_id,
                        current_wv_gen,
                        is_still_loading,
                        tab_exists,
                    )
                })
                .unwrap_or(false);
            if should_recover {
                let _ = recreate_tab_webview_for_reload(&app_w, &state_w, &tid_w);
            }
        });
    }

    #[cfg(target_os = "windows")]
    {
        let app_c = app.clone();
        let state_c = state.clone();
        let tid_c = tab_id.to_string();
        let dispatch_ok = wv
            .with_webview(move |platform_wv| {
                use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
                use windows_core::Interface;

                let ok = unsafe {
                    let controller = platform_wv.controller();
                    let _ = controller.SetIsVisible(true);
                    let _ = controller.NotifyParentWindowPositionChanged();
                    if let Ok(core_wv) = controller.CoreWebView2() {
                        if let Ok(wv3) = core_wv.cast::<ICoreWebView2_3>() {
                            let mut is_suspended = Default::default();
                            if wv3.IsSuspended(&mut is_suspended).is_ok() && is_suspended.as_bool() {
                                let _ = wv3.Resume();
                            }
                        }
                        let mut pid: u32 = 0;
                        let proc_ok = core_wv.BrowserProcessId(&mut pid).is_ok() && pid != 0;
                        proc_ok && core_wv.Reload().is_ok()
                    } else {
                        false
                    }
                };
                if !ok {
                    let app_bg = app_c.clone();
                    let state_bg = state_c.clone();
                    let tid_bg = tid_c.clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = recreate_tab_webview_for_reload(&app_bg, &state_bg, &tid_bg);
                    });
                }
            })
            .is_ok();
        if !dispatch_ok {
            let _ = recreate_tab_webview_for_reload(app, state, tab_id);
        }
        return;
    }

    #[cfg(not(target_os = "windows"))]
    {
        if wv.reload().is_err() {
            let _ = recreate_tab_webview_for_reload(app, state, tab_id);
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn attach_native_process_failed_hooks(
    _wv: &tauri::Webview,
    _app: AppHandle,
    _state: Arc<AppState>,
    _tab_id: String,
    _wv_gen: u64,
) {
}

#[cfg(target_os = "windows")]
fn attach_native_process_failed_hooks(
    wv: &tauri::Webview,
    app: AppHandle,
    state: Arc<AppState>,
    tab_id: String,
    wv_gen: u64,
) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2, ICoreWebView2ProcessFailedEventArgs,
        COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE,
        COREWEBVIEW2_PROCESS_FAILED_KIND_UNKNOWN_PROCESS_EXITED,
    };
    use webview2_com::ProcessFailedEventHandler;

    let _ = wv.with_webview(move |platform_wv| {
        unsafe {
            let Ok(core_wv) = platform_wv.controller().CoreWebView2() else {
                return;
            };
            let app_c = app.clone();
            let state_c = state.clone();
            let tid_c = tab_id.clone();
            let handler = ProcessFailedEventHandler::create(Box::new(
                move |_sender_opt: Option<ICoreWebView2>,
                      args_opt: Option<ICoreWebView2ProcessFailedEventArgs>| {
                    let is_current_gen = state_c
                        .tab_wv_gen
                        .read()
                        .ok()
                        .and_then(|m| m.get(&tid_c).copied())
                        == Some(wv_gen);
                    if !is_current_gen {
                        return Ok(());
                    }

                    let mut kind = Default::default();
                    if let Some(args) = args_opt {
                        unsafe {
                            let _ = args.ProcessFailedKind(&mut kind);
                        }
                    }

                    let app_bg = app_c.clone();
                    let state_bg = state_c.clone();
                    let tid_bg = tid_c.clone();

                    if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED {
                        // GPU restart can leave background/active DirectComposition surfaces blank;
                        // force a layout + visibility repaint on the active tab and flag background
                        // tabs for a forced repaint on next activation.
                        tauri::async_runtime::spawn(async move {
                            let live_ids: Vec<String> = state_bg
                                .live_webviews
                                .read()
                                .map(|g| g.iter().cloned().collect())
                                .unwrap_or_default();
                            let active_id = state_bg
                                .active_tab_id
                                .read()
                                .ok()
                                .and_then(|g| g.clone());
                            if let Ok(mut lc) = state_bg.tab_lifecycle.write() {
                                lc.mark_gpu_reset_for_background_tabs(&live_ids, active_id.as_deref());
                            }
                            tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                            if let Ok(mut cache) = state_bg.last_layout_rects.write() {
                                cache.clear();
                            }
                            sync_layout(&app_bg, &state_bg);
                        });
                        return Ok(());
                    }

                    let is_browser_exit = kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED;
                    let needs_recreate = is_browser_exit
                        || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                        || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE
                        || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_UNKNOWN_PROCESS_EXITED;

                    if needs_recreate {
                        tauri::async_runtime::spawn(async move {
                            let active_id = state_bg
                                .active_tab_id
                                .read()
                                .ok()
                                .and_then(|g| g.clone());
                            if is_browser_exit {
                                let live_ids: Vec<String> = state_bg
                                    .live_webviews
                                    .read()
                                    .map(|g| g.iter().cloned().collect())
                                    .unwrap_or_default();
                                if let Ok(mut crashed) = state_bg.crashed_tabs.write() {
                                    for other_tid in live_ids {
                                        if active_id.as_deref() != Some(other_tid.as_str()) {
                                            crashed.insert(other_tid);
                                        }
                                    }
                                }
                            }
                            let is_active = active_id.as_deref() == Some(tid_bg.as_str());
                            if is_active {
                                recover_dead_tab_webview(&app_bg, &state_bg, &tid_bg);
                            } else if let Ok(mut crashed) = state_bg.crashed_tabs.write() {
                                crashed.insert(tid_bg);
                            }
                        });
                    }
                    Ok(())
                },
            ));
            let mut token: i64 = 0;
            let _ = core_wv.add_ProcessFailed(&handler, &mut token);
        }
    });
}

#[cfg(target_os = "windows")]
fn handle_native_history_sync(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
    wv_gen: u64,
    source_url: Option<String>,
    can_back: bool,
    can_fwd: bool,
    is_new_document: Option<bool>,
    incognito: bool,
) {
    let is_current_gen = state
        .tab_wv_gen
        .read()
        .ok()
        .and_then(|m| m.get(tab_id).copied())
        == Some(wv_gen);
    if !is_current_gen {
        return;
    }

    let prev_native = state
        .tab_native_history
        .write()
        .ok()
        .and_then(|mut m| m.insert(tab_id.to_string(), (can_back, can_fwd)));

    let clean_url = source_url.filter(|u| {
        !u.is_empty()
            && !u.eq_ignore_ascii_case("about:blank")
            && is_allowed_web_navigation_url(u)
    });

    let mut url_changed = false;
    let mut tab_title_for_visit = String::new();
    if let Some(ref url_str) = clean_url {
        if let Ok(mut tabs) = state.tabs.write() {
            if let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) {
                if norm_history_url(&t.url) != norm_history_url(url_str) {
                    t.url = url_str.clone();
                    t.favicon = omnibox::favicon_url_for(url_str);
                    url_changed = true;
                }
                tab_title_for_visit = t.title.clone();
            }
        }

        if let Ok(mut map) = state.tab_history.write() {
            let (entries, idx) = map
                .entry(tab_id.to_string())
                .or_insert_with(|| (vec![], 0));
            let same_as_cur = entries
                .get(*idx)
                .map(|e| norm_history_url(&e.url) == norm_history_url(url_str))
                .unwrap_or(false);

            if same_as_cur {
                if let Some(cur) = entries.get_mut(*idx) {
                    cur.wv_gen = wv_gen;
                }
            } else if entries.is_empty() {
                entries.push(TabHistoryEntry {
                    url: url_str.clone(),
                    wv_gen,
                });
                *idx = 0;
            } else if !can_back {
                let earlier_match = (0..*idx)
                    .rev()
                    .take_while(|&i| entries[i].wv_gen == wv_gen)
                    .find(|&i| norm_history_url(&entries[i].url) == norm_history_url(url_str));
                if let Some(pos) = earlier_match {
                    *idx = pos;
                } else if can_fwd {
                    let span_start = (0..=*idx)
                        .rev()
                        .take_while(|&i| entries[i].wv_gen == wv_gen)
                        .last()
                        .unwrap_or(*idx);
                    *idx = span_start;
                    entries[span_start].url = url_str.clone();
                    entries[span_start].wv_gen = wv_gen;
                } else {
                    entries[*idx].url = url_str.clone();
                    entries[*idx].wv_gen = wv_gen;
                }
            } else if can_fwd {
                let prev_match = (*idx > 0
                    && entries[*idx - 1].wv_gen == wv_gen
                    && norm_history_url(&entries[*idx - 1].url) == norm_history_url(url_str))
                .then_some(*idx - 1);
                let next_match = (*idx + 1 < entries.len()
                    && entries[*idx + 1].wv_gen == wv_gen
                    && norm_history_url(&entries[*idx + 1].url) == norm_history_url(url_str))
                .then_some(*idx + 1);
                let any_in_gen = prev_match.or(next_match).or_else(|| {
                    entries
                        .iter()
                        .enumerate()
                        .find(|(_, e)| {
                            e.wv_gen == wv_gen
                                && norm_history_url(&e.url) == norm_history_url(url_str)
                        })
                        .map(|(i, _)| i)
                });
                if let Some(pos) = any_in_gen {
                    *idx = pos;
                } else {
                    entries[*idx].url = url_str.clone();
                    entries[*idx].wv_gen = wv_gen;
                }
            } else {
                if *idx + 1 < entries.len()
                    && entries[*idx + 1].wv_gen == wv_gen
                    && norm_history_url(&entries[*idx + 1].url) == norm_history_url(url_str)
                {
                    *idx += 1;
                } else {
                    if *idx + 1 < entries.len() {
                        entries.truncate(*idx + 1);
                    }
                    entries.push(TabHistoryEntry {
                        url: url_str.clone(),
                        wv_gen,
                    });
                    *idx = entries.len().saturating_sub(1);
                }
            }
        }

        if url_changed && is_new_document == Some(false) && !incognito {
            let fav = omnibox::favicon_url_for(url_str);
            let st_bg = state.storage.clone();
            let u_bg = url_str.clone();
            let t_bg = if tab_title_for_visit.is_empty() {
                extract_host(url_str).unwrap_or_else(|| url_str.clone())
            } else {
                tab_title_for_visit
            };
            tauri::async_runtime::spawn_blocking(move || {
                let _ = st_bg.record_visit(&u_bg, &t_bg, fav.as_deref());
            });
        }
    }

    let prev_caps = state
        .tabs
        .read()
        .ok()
        .and_then(|tabs| {
            tabs.iter()
                .find(|t| t.id == tab_id)
                .map(|t| (t.can_go_back, t.can_go_forward))
        });
    let new_caps = compute_tab_nav_caps(state, tab_id);

    if url_changed || is_new_document == Some(true) {
        if let Ok(mut lc) = state.tab_lifecycle.write() {
            lc.mark_load_progress(tab_id, wv_gen);
        }
    }

    if url_changed || prev_caps != Some(new_caps) || prev_native != Some((can_back, can_fwd)) {
        state.emit_state(app);
    }
}

#[cfg(not(target_os = "windows"))]
fn attach_native_history_hooks(
    _wv: &tauri::Webview,
    _app: AppHandle,
    _state: Arc<AppState>,
    _tab_id: String,
    _wv_gen: u64,
    _incognito: bool,
) {
}

#[cfg(target_os = "windows")]
fn attach_native_history_hooks(
    wv: &tauri::Webview,
    app: AppHandle,
    state: Arc<AppState>,
    tab_id: String,
    wv_gen: u64,
    incognito: bool,
) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2, ICoreWebView2SourceChangedEventArgs,
    };
    use webview2_com::{take_pwstr, HistoryChangedEventHandler, SourceChangedEventHandler};
    use windows_core::PWSTR;

    let _ = wv.with_webview(move |platform_wv| {
        unsafe {
            let Ok(core_wv) = platform_wv.controller().CoreWebView2() else {
                return;
            };

            let app_s = app.clone();
            let state_s = state.clone();
            let tid_s = tab_id.clone();
            let source_handler = SourceChangedEventHandler::create(Box::new(
                move |sender_opt: Option<ICoreWebView2>,
                      args_opt: Option<ICoreWebView2SourceChangedEventArgs>| {
                    let mut source_url = None;
                    let mut can_back = Default::default();
                    let mut can_fwd = Default::default();
                    let mut is_new_doc_opt = None;
                    if let Some(args) = args_opt {
                        let mut is_new_doc = Default::default();
                        if unsafe { args.IsNewDocument(&mut is_new_doc) }.is_ok() {
                            is_new_doc_opt = Some(is_new_doc.as_bool());
                        }
                    }
                    if let Some(sender) = sender_opt {
                        unsafe {
                            let mut uri_ptr = PWSTR::null();
                            if sender.Source(&mut uri_ptr).is_ok() && !uri_ptr.is_null() {
                                source_url = Some(take_pwstr(uri_ptr));
                            }
                            let _ = sender.CanGoBack(&mut can_back);
                            let _ = sender.CanGoForward(&mut can_fwd);
                        }
                    }
                    handle_native_history_sync(
                        &app_s,
                        &state_s,
                        &tid_s,
                        wv_gen,
                        source_url,
                        can_back.as_bool(),
                        can_fwd.as_bool(),
                        is_new_doc_opt,
                        incognito,
                    );
                    Ok(())
                },
            ));
            let mut source_tok: i64 = 0;
            let _ = core_wv.add_SourceChanged(&source_handler, &mut source_tok);

            let app_h = app.clone();
            let state_h = state.clone();
            let tid_h = tab_id.clone();
            let history_handler = HistoryChangedEventHandler::create(Box::new(
                move |sender_opt: Option<ICoreWebView2>, _args| {
                    let mut source_url = None;
                    let mut can_back = Default::default();
                    let mut can_fwd = Default::default();
                    if let Some(sender) = sender_opt {
                        unsafe {
                            let mut uri_ptr = PWSTR::null();
                            if sender.Source(&mut uri_ptr).is_ok() && !uri_ptr.is_null() {
                                source_url = Some(take_pwstr(uri_ptr));
                            }
                            let _ = sender.CanGoBack(&mut can_back);
                            let _ = sender.CanGoForward(&mut can_fwd);
                        }
                    }
                    handle_native_history_sync(
                        &app_h,
                        &state_h,
                        &tid_h,
                        wv_gen,
                        source_url,
                        can_back.as_bool(),
                        can_fwd.as_bool(),
                        None,
                        incognito,
                    );
                    Ok(())
                },
            ));
            let mut history_tok: i64 = 0;
            let _ = core_wv.add_HistoryChanged(&history_handler, &mut history_tok);
        }
    });
}

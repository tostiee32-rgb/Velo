import { DurableObject } from "cloudflare:workers";

const FLOW_ICON_B64 = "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";
const PWA_ETAG = "\"velo-flow-cloud-v16\"";
const PWA_HTML = "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"UTF-8\" />\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1, maximum-scale=1, user-scalable=no, viewport-fit=cover\" />\n<meta name=\"apple-mobile-web-app-capable\" content=\"yes\" />\n<meta name=\"apple-mobile-web-app-status-bar-style\" content=\"black-translucent\" />\n<meta name=\"apple-mobile-web-app-title\" content=\"Velo Flow\" />\n<meta name=\"theme-color\" content=\"#0b0c10\" />\n<link rel=\"manifest\" href=\"/manifest.webmanifest\" />\n<link rel=\"apple-touch-icon\" href=\"/apple-touch-icon.png?v=16\" />\n<link rel=\"icon\" type=\"image/png\" href=\"/icon-256.png?v=16\" />\n<title>Velo Flow</title>\n<style>\n  :root {\n    --bg: #0b0c10;\n    --surface: #14161c;\n    --surface-2: #1f222c;\n    --bubble-in: #1d2029;\n    --bubble-out: #2563eb;\n    --border: rgba(255,255,255,0.08);\n    --border-strong: rgba(255,255,255,0.14);\n    --text: #f3f4f6;\n    --muted: #8e93a2;\n    --accent: #3b82f6;\n    --danger: #ef4444;\n    --success: #22c55e;\n    --composer-rest-pb: 6px;\n    --kb: 0px;\n    --vv-top: 0px;\n    --vv-h: 100%;\n    --top-h: 56px;\n    --composer-h: 60px;\n  }\n  * { box-sizing: border-box; -webkit-tap-highlight-color: transparent; }\n  html, body {\n    position: fixed;\n    inset: 0;\n    margin: 0; padding: 0; width: 100%; height: 100%;\n    overflow: hidden; overscroll-behavior: none;\n    background: var(--bg); color: var(--text);\n    font-family: -apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Segoe UI\", Roboto, sans-serif;\n    -webkit-font-smoothing: antialiased;\n  }\n  .hidden { display: none !important; }\n\n  #appShell {\n    position: fixed;\n    inset: 0;\n    overflow: hidden;\n    background: var(--bg);\n  }\n\n  #topChrome {\n    position: fixed;\n    top: 0; left: 0; right: 0;\n    z-index: 25;\n    touch-action: none;\n    transform: translate3d(0, var(--vv-top), 0);\n    will-change: transform;\n  }\n  #topChrome::before {\n    content: \"\";\n    position: absolute;\n    left: 0; right: 0; bottom: 100%;\n    height: 160px;\n    background: var(--bg);\n    pointer-events: none;\n  }\n\n  header {\n    padding: calc(10px + env(safe-area-inset-top)) 14px 10px;\n    background: rgba(11,12,16,0.94);\n    border-bottom: 1px solid var(--border);\n    display: flex; align-items: center; justify-content: space-between; gap: 8px;\n  }\n  .brand { display: flex; align-items: center; gap: 10px; min-width: 0; }\n  .logo {\n    width: 30px; height: 30px; border-radius: 9px;\n    display: grid; place-items: center; flex-shrink: 0; overflow: hidden; background: #000000; border: 1px solid rgba(255,255,255,0.14);\n  }\n  .logo img { width: 100%; height: 100%; display: block; object-fit: cover; }\n  .brand-title { font-weight: 650; font-size: 16px; letter-spacing: -0.02em; line-height: 1.15; }\n  .header-right { display: flex; align-items: center; gap: 6px; }\n  .status {\n    display: inline-flex; align-items: center; gap: 5px;\n    font-size: 11px; font-weight: 500; color: var(--muted);\n    background: var(--surface); border: 1px solid var(--border);\n    padding: 4px 9px; border-radius: 99px; cursor: pointer;\n  }\n  .dot { width: 7px; height: 7px; border-radius: 50%; background: #f59e0b; }\n  .dot.live { background: var(--success); box-shadow: 0 0 8px rgba(34,197,94,0.65); }\n  .dot.err { background: var(--danger); }\n\n  #connBanner {\n    padding: 7px 14px; font-size: 12px;\n    background: rgba(239,68,68,0.16); border-bottom: 1px solid rgba(239,68,68,0.28);\n    color: #fecaca; display: flex; align-items: center; justify-content: space-between; gap: 10px;\n  }\n  #connBanner.info {\n    background: rgba(59,130,246,0.16); border-bottom-color: rgba(59,130,246,0.28); color: #bfdbfe;\n  }\n  #connBanner button {\n    padding: 4px 10px; font-size: 11.5px; border-radius: 8px; flex-shrink: 0;\n    background: rgba(255,255,255,0.12); color: var(--text); border: none; cursor: pointer;\n  }\n\n  main {\n    position: fixed;\n    left: 0; right: 0; top: 0;\n    height: var(--vv-h);\n    transform: translate3d(0, var(--vv-top), 0);\n    transition: height 0.26s cubic-bezier(0.38, 0.7, 0.125, 1);\n    will-change: transform, height;\n    overflow-y: auto;\n    -webkit-overflow-scrolling: touch;\n    overscroll-behavior-y: contain;\n    padding-top: calc(var(--top-h) + 10px);\n    padding-bottom: calc(var(--composer-h) + 10px);\n    padding-left: 12px;\n    padding-right: 12px;\n  }\n  body.vv-panning main,\n  body.vv-panning #composerBar {\n    transition: none !important;\n  }\n  .main-inner {\n    width: 100%;\n    max-width: 720px;\n    margin: 0 auto;\n  }\n  #feedScreen .main-inner {\n    min-height: 100%;\n    display: flex;\n    flex-direction: column;\n    justify-content: flex-end;\n  }\n\n  .card {\n    background: var(--surface); border: 1px solid var(--border);\n    border-radius: 16px; padding: 18px;\n  }\n  .pair-box {\n    max-width: 420px; margin: 28px auto 0;\n    display: flex; flex-direction: column; gap: 12px; text-align: center;\n  }\n  .pair-box h2 { margin: 0; font-size: 19px; font-weight: 650; letter-spacing: -0.02em; }\n  .pair-box p { margin: 0; color: var(--muted); font-size: 13.5px; line-height: 1.5; }\n  input[type=\"text\"], textarea {\n    width: 100%; background: var(--surface-2); border: 1px solid var(--border-strong);\n    color: var(--text); border-radius: 12px; padding: 11px 13px;\n    font-size: 16px; outline: none; font-family: inherit;\n  }\n  input[type=\"text\"]:focus, textarea:focus { border-color: var(--accent); }\n  button {\n    border: none; border-radius: 12px; padding: 10px 15px;\n    background: var(--accent); color: #fff; font-size: 14px; font-weight: 600;\n    cursor: pointer; font-family: inherit;\n  }\n  button:active { opacity: 0.82; }\n  button.ghost {\n    background: rgba(255,255,255,0.07); color: var(--text);\n    border: 1px solid var(--border); font-weight: 500;\n  }\n  button.danger {\n    background: rgba(239,68,68,0.16); color: #fca5a5;\n    border: 1px solid rgba(239,68,68,0.28); font-weight: 500;\n  }\n\n  .chat-list { display: flex; flex-direction: column; gap: 8px; padding-bottom: 4px; }\n  .chat-row { display: flex; flex-direction: column; align-items: flex-start; max-width: 84%; }\n  .chat-row.mine { align-self: flex-end; align-items: flex-end; }\n  .chat-row.pending { opacity: 0.72; }\n  .chat-sender { font-size: 11px; color: var(--muted); margin: 0 10px 3px; }\n  .chat-bubble {\n    background: var(--bubble-in); color: var(--text);\n    border: 1px solid var(--border); border-radius: 18px 18px 18px 5px;\n    padding: 8px 12px 6px; font-size: 15px; line-height: 1.4;\n    word-break: break-word; max-width: 100%;\n  }\n  .chat-row.mine .chat-bubble {\n    background: var(--bubble-out); color: #fff; border-color: transparent;\n    border-radius: 18px 18px 5px 18px;\n  }\n  .chat-bubble.img-bubble { padding: 4px; overflow: hidden; }\n  .chat-bubble.img-bubble img {\n    display: block; max-width: 240px; max-height: 300px; min-width: 120px; min-height: 90px;\n    object-fit: cover; border-radius: 14px; background: rgba(255,255,255,0.05);\n  }\n  .chat-bubble.img-bubble .chat-time { padding: 3px 7px 2px; }\n  .chat-text { white-space: pre-wrap; margin: 0; }\n  .chat-bubble a { color: #93c5fd; text-decoration: underline; word-break: break-all; }\n  .chat-row.mine .chat-bubble a { color: #e0f2fe; }\n  .chat-link-sub { font-size: 11px; opacity: 0.72; margin-top: 2px; word-break: break-all; }\n  .chat-file-row { display: flex; align-items: center; justify-content: space-between; gap: 10px; }\n  .chat-file-info { min-width: 0; flex: 1; }\n  .chat-file-name { font-weight: 600; word-break: break-word; }\n  .chat-file-meta { font-size: 11px; opacity: 0.75; margin-top: 2px; }\n  .chat-dl-btn {\n    flex-shrink: 0; border: 1px solid rgba(255,255,255,0.22);\n    background: rgba(255,255,255,0.14); color: #fff;\n    border-radius: 10px; padding: 6px 10px; font-size: 12px; font-weight: 600;\n    cursor: pointer; white-space: nowrap;\n  }\n  .chat-dl-btn:active { opacity: 0.75; }\n  .chat-dl-btn[disabled] { opacity: 0.55; }\n  .chat-time {\n    display: flex; align-items: center; justify-content: flex-end; gap: 5px;\n    font-size: 10px; opacity: 0.68; margin-top: 3px;\n  }\n  .chat-pin-tag {\n    font-size: 10px; padding: 1px 6px; border-radius: 99px;\n    background: rgba(255,255,255,0.16);\n  }\n  .chat-actions { display: none; gap: 5px; margin-top: 5px; flex-wrap: wrap; }\n  .chat-row.show-actions .chat-actions { display: flex; }\n  .chat-actions button { padding: 5px 10px; font-size: 11.5px; border-radius: 8px; }\n  .empty { text-align: center; padding: 56px 20px; color: var(--muted); font-size: 14px; line-height: 1.5; }\n\n  #composerBar {\n    position: fixed;\n    left: 0; right: 0; bottom: 0;\n    z-index: 30;\n    touch-action: none;\n    background: rgba(11,12,16,0.96);\n    border-top: 1px solid var(--border);\n    padding: 6px 10px var(--composer-rest-pb);\n    transform: translate3d(0, calc(-1 * var(--kb)), 0);\n    transition: transform 0.26s cubic-bezier(0.38, 0.7, 0.125, 1);\n    will-change: transform;\n  }\n  body.kb-open #composerBar {\n    padding-bottom: 6px;\n  }\n  .composer-inner {\n    max-width: 720px; margin: 0 auto;\n    display: flex; align-items: flex-end; gap: 8px;\n  }\n  .attach-btn {\n    width: 38px; height: 38px; border-radius: 50%; flex-shrink: 0; padding: 0;\n    display: inline-flex; align-items: center; justify-content: center;\n    background: var(--surface-2); border: 1px solid var(--border-strong); color: var(--text);\n    cursor: pointer; user-select: none; -webkit-user-select: none;\n    touch-action: manipulation;\n  }\n  .attach-btn:active { opacity: 0.78; }\n  .msg-input-wrap {\n    flex: 1; min-width: 0; display: flex; align-items: center;\n    background: var(--surface-2); border: 1px solid var(--border-strong);\n    border-radius: 20px; padding: 2px 12px;\n    overflow: hidden;\n  }\n  .msg-input-wrap:focus-within { border-color: var(--accent); }\n  #msgInput {\n    background: transparent; border: none; padding: 7px 0;\n    min-height: 34px; max-height: 116px; resize: none;\n    line-height: 1.35; font-size: 16px; border-radius: 0;\n  }\n  .send-btn {\n    width: 38px; height: 38px; border-radius: 50%; padding: 0; flex-shrink: 0;\n    display: inline-flex; align-items: center; justify-content: center;\n    background: var(--accent); color: #fff;\n    touch-action: manipulation;\n  }\n\n  /* Native iOS file picker anchor permanently sits at the exact resting coordinates of the + button */\n  .native-file-anchor {\n    position: fixed;\n    left: max(10px, calc(50% - 350px));\n    bottom: var(--composer-rest-pb);\n    width: 38px;\n    height: 38px;\n    opacity: 0;\n    pointer-events: none;\n    z-index: 0;\n    margin: 0;\n    padding: 0;\n    border: 0;\n  }\n\n  .tip-card {\n    background: var(--surface); border: 1px solid var(--border);\n    border-radius: 14px; padding: 12px 14px; margin-bottom: 10px;\n    font-size: 13px; line-height: 1.5; color: var(--muted);\n  }\n</style>\n</head>\n<body>\n<input id=\"nativeFileInput\" type=\"file\" multiple class=\"native-file-anchor\" tabindex=\"-1\" />\n\n<div id=\"appShell\">\n  <div id=\"topChrome\">\n    <header>\n      <div class=\"brand\">\n        <div class=\"logo\"><img src=\"/icon-256.png?v=16\" alt=\"Velo Flow\" /></div>\n        <div class=\"brand-title\">Velo Flow</div>\n      </div>\n      <div class=\"header-right\">\n        <div class=\"status\" id=\"statusPill\"><span class=\"dot\" id=\"wsDot\"></span><span id=\"wsLabel\">Connecting</span></div>\n        <button class=\"ghost hidden\" id=\"iosHelpBtn\" style=\"padding:5px 9px;font-size:12px\">Home Screen</button>\n        <button class=\"ghost hidden\" id=\"unpairBtn\" style=\"padding:5px 9px;font-size:12px\">Unpair</button>\n      </div>\n    </header>\n    <div id=\"connBanner\" class=\"hidden\">\n      <span id=\"connBannerText\">Connection issue</span>\n      <button id=\"connRetryBtn\" type=\"button\">Retry</button>\n    </div>\n  </div>\n\n  <main id=\"pairScreen\" class=\"hidden\">\n    <div class=\"main-inner\">\n      <div class=\"card pair-box\">\n        <h2>Connect to Velo Flow</h2>\n        <p>Scan the QR code in <strong>Velo \u2192 velo://flow</strong> with your iPhone Camera, or paste your pairing link below.</p>\n        <input id=\"linkInput\" type=\"text\" placeholder=\"Paste https://.../#cloud=1&room=...\" autocomplete=\"off\" autocorrect=\"off\" autocapitalize=\"off\" spellcheck=\"false\" />\n        <input id=\"deviceInput\" type=\"text\" placeholder=\"Device name (e.g. iPhone)\" maxlength=\"40\" />\n        <button id=\"pairSubmit\" type=\"button\">Connect</button>\n        <div id=\"pairErr\" style=\"color:#f87171;font-size:13px\"></div>\n      </div>\n    </div>\n  </main>\n\n  <main id=\"feedScreen\" class=\"hidden\">\n    <div class=\"main-inner\">\n      <div id=\"iosHelpCard\" class=\"tip-card hidden\">\n        <div style=\"display:flex;justify-content:space-between;align-items:center;margin-bottom:6px\">\n          <strong style=\"color:var(--text);font-size:13.5px\">Add to iOS Home Screen</strong>\n          <button class=\"ghost\" id=\"iosHelpClose\" type=\"button\" style=\"padding:2px 8px;font-size:12px\">&times;</button>\n        </div>\n        In Safari, tap <strong>Share \u2192 Add to Home Screen</strong>. Because your encrypted pairing key stays in the URL hash, the Home Screen app opens already paired with no code needed.\n      </div>\n      <div id=\"itemsList\" class=\"chat-list\"></div>\n    </div>\n  </main>\n\n  <div id=\"composerBar\" class=\"hidden\">\n    <div class=\"composer-inner\">\n      <label class=\"attach-btn\" id=\"attachBtn\" for=\"nativeFileInput\" role=\"button\" aria-label=\"Attach photo or file\">\n        <svg viewBox=\"0 -960 960 960\" width=\"21\" height=\"21\" fill=\"currentColor\"><path d=\"M440-440H240q-17 0-28.5-11.5T200-480q0-17 11.5-28.5T240-520h200v-200q0-17 11.5-28.5T480-760q17 0 28.5 11.5T520-720v200h200q17 0 28.5 11.5T760-480q0 17-11.5 28.5T720-440H520v200q0 17-11.5 28.5T480-200q-17 0-28.5-11.5T440-240v-200Z\"/></svg>\n      </label>\n      <div class=\"msg-input-wrap\">\n        <textarea id=\"msgInput\" rows=\"1\" placeholder=\"Message Velo Flow...\"></textarea>\n      </div>\n      <button type=\"button\" class=\"send-btn\" id=\"sendBtn\" aria-label=\"Send message\">\n        <svg viewBox=\"0 -960 960 960\" width=\"19\" height=\"19\" fill=\"currentColor\"><path d=\"M120-160v-640l760 320-760 320Zm80-120 474-200-474-200v140l240 60-240 60v140Z\"/></svg>\n      </button>\n    </div>\n  </div>\n</div>\n\n<script>\n(() => {\n  const DEV_KEY = 'velo_flow_device_name';\n  const CLOUD_KEY = 'velo_flow_cloud_creds_v1';\n  const CACHE_KEY = 'velo_flow_items_cache_v4';\n  const $ = (id) => document.getElementById(id);\n\n  const isStandalone = !!(window.navigator.standalone || (window.matchMedia && window.matchMedia('(display-mode: standalone)').matches));\n\n  let myDeviceName = localStorage.getItem(DEV_KEY) || '';\n  if (!myDeviceName) {\n    const ua = navigator.userAgent;\n    myDeviceName = /iPhone/.test(ua) ? 'iPhone' : /iPad/.test(ua) ? 'iPad' : /Android/.test(ua) ? 'Android' : 'Web';\n  }\n  $('deviceInput').value = myDeviceName;\n\n  let cloudCreds = null;\n  try {\n    const raw = localStorage.getItem(CLOUD_KEY);\n    if (raw) cloudCreds = JSON.parse(raw);\n  } catch (_) {}\n\n  let items = [];\n  let lastSeq = 0;\n  try {\n    const raw = localStorage.getItem(CACHE_KEY);\n    if (raw) {\n      const parsed = JSON.parse(raw);\n      if (parsed && Array.isArray(parsed.items)) {\n        items = parsed.items;\n        lastSeq = Number(parsed.seq || 0);\n      }\n    }\n  } catch (_) {}\n\n  let ws = null;\n  let wsPingIv = null;\n  let reconnectTimer = null;\n  let httpFallbackTimer = null;\n  let reconnectAttempts = 0;\n  let activeActionRowId = null;\n  let cloudAesKey = null;\n  const decryptedBlobUrls = new Map();\n  const pendingAcks = new Map();\n  const inFlightImgIds = new Set();\n  const imgQueue = [];\n  let activeImgFetches = 0;\n  const MAX_IMG_CONCURRENCY = 3;\n\n  function hasCreds() {\n    return !!(cloudCreds && cloudCreds.room && cloudCreds.key && cloudCreds.auth);\n  }\n\n  function buildPairHash(c) {\n    return `#cloud=1&room=${encodeURIComponent(c.room)}&key=${encodeURIComponent(c.key)}&auth=${encodeURIComponent(c.auth)}`;\n  }\n\n  function parsePairHash(raw) {\n    const s = String(raw || '').trim();\n    const idx = s.indexOf('#');\n    const frag = idx >= 0 ? s.slice(idx + 1) : s;\n    const p = new URLSearchParams(frag);\n    const room = (p.get('room') || '').trim();\n    const key = (p.get('key') || '').trim();\n    const auth = (p.get('auth') || '').trim();\n    if (room.length >= 12 && key.length >= 32 && auth.length >= 16) {\n      return { room, key, auth };\n    }\n    return null;\n  }\n\n  function syncSafariHash() {\n    if (!isStandalone && hasCreds()) {\n      const desired = buildPairHash(cloudCreds);\n      if (location.hash !== desired) {\n        try { history.replaceState(null, '', '/' + desired); } catch (_) {}\n      }\n    }\n  }\n\n  if ('serviceWorker' in navigator && window.isSecureContext) {\n    let swReloaded = false;\n    navigator.serviceWorker.addEventListener('controllerchange', () => {\n      if (swReloaded) return;\n      swReloaded = true;\n      location.reload();\n    });\n    navigator.serviceWorker.register('/sw.js', { scope: '/', updateViaCache: 'none' })\n      .then((reg) => { reg.update().catch(() => {}); })\n      .catch(() => {});\n  }\n\n  function saveCache() {\n    try {\n      const clean = items.filter(i => !String(i.id || '').startsWith('tmp_')).slice(0, 80).map(i => {\n        const c = { ...i };\n        delete c._localPreviewUrl;\n        delete c._statusText;\n        return c;\n      });\n      localStorage.setItem(CACHE_KEY, JSON.stringify({ seq: lastSeq, items: clean }));\n    } catch (_) {}\n  }\n\n  function measureChrome() {\n    const topEl = $('topChrome');\n    const compEl = $('composerBar');\n    if (topEl) document.documentElement.style.setProperty('--top-h', topEl.offsetHeight + 'px');\n    if (compEl && !compEl.classList.contains('hidden')) {\n      document.documentElement.style.setProperty('--composer-h', compEl.offsetHeight + 'px');\n    }\n  }\n\n  function showBanner(msg, isInfo = false) {\n    const b = $('connBanner');\n    if (!msg) {\n      b.classList.add('hidden');\n      measureChrome();\n      return;\n    }\n    $('connBannerText').textContent = msg;\n    b.classList.toggle('info', !!isInfo);\n    b.classList.remove('hidden');\n    measureChrome();\n  }\n\n  function setStatus(state, label) {\n    const dot = $('wsDot');\n    dot.classList.toggle('live', state === 'live');\n    dot.classList.toggle('err', state === 'err');\n    $('wsLabel').textContent = label;\n  }\n\n  // === AES-256-GCM E2EE ===\n  function b64UrlToBytes(str) {\n    let s = String(str || '').replace(/-/g, '+').replace(/_/g, '/');\n    while (s.length % 4) s += '=';\n    const bin = atob(s);\n    const out = new Uint8Array(bin.length);\n    for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);\n    return out;\n  }\n  function bytesToB64(bytes) {\n    let bin = '';\n    for (let i = 0; i < bytes.length; i += 0x8000) {\n      bin += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));\n    }\n    return btoa(bin);\n  }\n  function b64ToBytes(b64) {\n    const bin = atob(b64);\n    const out = new Uint8Array(bin.length);\n    for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);\n    return out;\n  }\n  async function ensureKey() {\n    if (cloudAesKey) return cloudAesKey;\n    if (!hasCreds() || !crypto.subtle) return null;\n    cloudAesKey = await crypto.subtle.importKey('raw', b64UrlToBytes(cloudCreds.key), { name: 'AES-GCM' }, false, ['encrypt', 'decrypt']);\n    return cloudAesKey;\n  }\n  async function encryptBytes(plain) {\n    const key = await ensureKey();\n    const iv = crypto.getRandomValues(new Uint8Array(12));\n    const ct = new Uint8Array(await crypto.subtle.encrypt({ name: 'AES-GCM', iv }, key, plain));\n    const out = new Uint8Array(12 + ct.length);\n    out.set(iv, 0);\n    out.set(ct, 12);\n    return out;\n  }\n  async function decryptBytes(wire) {\n    const key = await ensureKey();\n    if (!wire || wire.length < 28) throw new Error('Bad ciphertext');\n    const pt = await crypto.subtle.decrypt({ name: 'AES-GCM', iv: wire.subarray(0, 12) }, key, wire.subarray(12));\n    return new Uint8Array(pt);\n  }\n  async function encryptJson(obj) {\n    return bytesToB64(await encryptBytes(new TextEncoder().encode(JSON.stringify(obj))));\n  }\n  async function decryptJson(b64) {\n    return JSON.parse(new TextDecoder().decode(await decryptBytes(b64ToBytes(b64))));\n  }\n\n  // === Synchronized Zero-Pan iOS Keyboard & VisualViewport Controller ===\n  const KB_H_KEY = 'velo_flow_kb_h_v1';\n  let savedKbHeights = { p: 336, l: 220 };\n  try {\n    const rawKb = localStorage.getItem(KB_H_KEY);\n    if (rawKb) {\n      const parsed = JSON.parse(rawKb);\n      if (parsed && parsed.p >= 180) savedKbHeights.p = parsed.p;\n      if (parsed && parsed.l >= 140) savedKbHeights.l = parsed.l;\n    }\n  } catch (_) {}\n\n  function getPredictedKbH() {\n    const isLandscape = window.innerWidth > window.innerHeight;\n    return isLandscape ? savedKbHeights.l : savedKbHeights.p;\n  }\n  function rememberKbH(px) {\n    if (px < 160 || px > 520) return;\n    const isLandscape = window.innerWidth > window.innerHeight;\n    const key = isLandscape ? 'l' : 'p';\n    if (savedKbHeights[key] !== px) {\n      savedKbHeights[key] = px;\n      try { localStorage.setItem(KB_H_KEY, JSON.stringify(savedKbHeights)); } catch (_) {}\n    }\n  }\n\n  let isKbOpen = false;\n  let lastKbPx = -1;\n  let lastTopPx = -1;\n  let lastVisH = -1;\n  let openingKbUntil = 0;\n  let closingKbUntil = 0;\n  let scrollPinUntil = 0;\n  let scrollPinRaf = 0;\n\n  function scrollToBottom() {\n    const feed = $('feedScreen');\n    if (!feed || feed.classList.contains('hidden')) return;\n    feed.scrollTop = feed.scrollHeight;\n  }\n\n  function pinBottomFor(ms = 320) {\n    scrollPinUntil = performance.now() + ms;\n    if (scrollPinRaf) return;\n    const step = () => {\n      scrollToBottom();\n      if (performance.now() < scrollPinUntil) {\n        scrollPinRaf = requestAnimationFrame(step);\n      } else {\n        scrollPinRaf = 0;\n      }\n    };\n    scrollPinRaf = requestAnimationFrame(step);\n  }\n\n  function setLayoutVars(topPx, liftPx, visH, kbOpenNow) {\n    const wasKbOpen = isKbOpen;\n    const visChanged = visH !== lastVisH || liftPx !== lastKbPx;\n    isKbOpen = kbOpenNow;\n\n    document.body.classList.toggle('vv-panning', topPx > 12);\n    if (topPx !== lastTopPx) {\n      lastTopPx = topPx;\n      document.documentElement.style.setProperty('--vv-top', topPx + 'px');\n    }\n    if (liftPx !== lastKbPx) {\n      lastKbPx = liftPx;\n      document.documentElement.style.setProperty('--kb', liftPx + 'px');\n    }\n    if (visH !== lastVisH) {\n      lastVisH = visH;\n      document.documentElement.style.setProperty('--vv-h', visH + 'px');\n    }\n    document.body.classList.toggle('kb-open', isKbOpen);\n\n    if ((!wasKbOpen && isKbOpen) || (isKbOpen && visChanged)) {\n      pinBottomFor(320);\n    }\n  }\n\n  function dismissKeyboardSmoothly() {\n    const layoutH = document.documentElement.clientHeight || window.innerHeight;\n    openingKbUntil = 0;\n    closingKbUntil = performance.now() + 450;\n    if (document.activeElement === $('msgInput')) {\n      $('msgInput').blur();\n    }\n    if (window.scrollY !== 0) window.scrollTo(0, 0);\n    setLayoutVars(0, 0, layoutH, false);\n  }\n\n  function applyViewportNow() {\n    const vv = window.visualViewport;\n    const layoutH = document.documentElement.clientHeight || window.innerHeight;\n\n    if (vv) {\n      const kbTotal = Math.max(0, Math.round(layoutH - vv.height));\n\n      // Keep smooth upward glide running until iOS fires visualViewport.resize with the true keyboard height\n      if (performance.now() < openingKbUntil && document.activeElement === $('msgInput')) {\n        if (kbTotal < 120) return;\n        openingKbUntil = 0;\n      }\n\n      // Keep smooth downward glide running while keyboard finishes closing\n      if (performance.now() < closingKbUntil && document.activeElement !== $('msgInput')) {\n        if (kbTotal >= 120) return;\n        closingKbUntil = 0;\n      }\n\n      const topPx = Math.max(0, Math.round(vv.offsetTop));\n      if (kbTotal >= 120) {\n        rememberKbH(kbTotal);\n        const visH = Math.max(180, Math.round(vv.height));\n        const liftPx = Math.max(0, Math.round(layoutH - vv.height - vv.offsetTop));\n        setLayoutVars(topPx, liftPx, visH, true);\n      } else {\n        if (window.scrollY !== 0) window.scrollTo(0, 0);\n        setLayoutVars(0, 0, layoutH, false);\n      }\n      return;\n    }\n\n    setLayoutVars(0, 0, layoutH, false);\n  }\n\n  function scheduleViewportSync() {\n    applyViewportNow();\n  }\n\n  if (window.visualViewport) {\n    window.visualViewport.addEventListener('resize', applyViewportNow);\n    window.visualViewport.addEventListener('scroll', applyViewportNow);\n  }\n  window.addEventListener('resize', () => { measureChrome(); applyViewportNow(); });\n  window.addEventListener('orientationchange', () => {\n    setTimeout(() => { measureChrome(); applyViewportNow(); }, 220);\n  });\n\n  // Prevent iOS rubber-band dragging on header / composer from shifting the visual viewport\n  document.addEventListener('touchmove', (e) => {\n    if (e.target && e.target.closest && e.target.closest('#feedScreen, #pairScreen, #msgInput')) return;\n    e.preventDefault();\n  }, { passive: false });\n\n  // === Zero-Pan Focus + Synchronized Upward Glide ===\n  // 1) Briefly lift #msgInput's rect into the top visible half during focus() so iOS never scrolls the header off-screen.\n  // 2) Immediately glide #composerBar & #feedScreen up with the predicted keyboard height so the chat bar rises in lockstep with the keyboard.\n  let inputTouchStart = null;\n  const msgWrap = $('msgInput').closest('.msg-input-wrap') || $('msgInput');\n\n  function focusInputWithoutViewportPan() {\n    const inp = $('msgInput');\n    if (!inp || document.activeElement === inp) return;\n    closingKbUntil = 0;\n    const layoutH = document.documentElement.clientHeight || window.innerHeight;\n    const rect = inp.getBoundingClientRect();\n    const liftToTop = Math.max(0, Math.round(rect.top - 96));\n    if (liftToTop > 40) {\n      inp.style.opacity = '0';\n      inp.style.transform = `translate3d(0, -${liftToTop}px, 0)`;\n    }\n    try {\n      inp.focus({ preventScroll: true });\n    } catch (_) {\n      inp.focus();\n    }\n    const predKb = getPredictedKbH();\n    openingKbUntil = performance.now() + 450;\n    requestAnimationFrame(() => {\n      inp.style.transform = '';\n      inp.style.opacity = '';\n      setLayoutVars(0, predKb, Math.max(180, layoutH - predKb), true);\n    });\n  }\n\n  msgWrap.addEventListener('touchstart', (e) => {\n    if (e.touches && e.touches.length === 1) {\n      inputTouchStart = { x: e.touches[0].clientX, y: e.touches[0].clientY };\n    }\n  }, { passive: true });\n\n  msgWrap.addEventListener('touchend', (e) => {\n    if (document.activeElement === $('msgInput')) return;\n    if (!inputTouchStart || !e.changedTouches || !e.changedTouches.length) return;\n    const t = e.changedTouches[0];\n    const dx = Math.abs(t.clientX - inputTouchStart.x);\n    const dy = Math.abs(t.clientY - inputTouchStart.y);\n    inputTouchStart = null;\n    if (dx < 16 && dy < 16) {\n      e.preventDefault();\n      focusInputWithoutViewportPan();\n    }\n  }, { passive: false });\n\n  $('msgInput').addEventListener('focus', () => {\n    closingKbUntil = 0;\n    requestAnimationFrame(applyViewportNow);\n  });\n  $('msgInput').addEventListener('blur', () => {\n    dismissKeyboardSmoothly();\n  });\n\n  measureChrome();\n  applyViewportNow();\n\n  // === Screens ===\n  function enterPair() {\n    clearTimeout(reconnectTimer);\n    clearTimeout(httpFallbackTimer);\n    showBanner('');\n    $('pairScreen').classList.remove('hidden');\n    $('feedScreen').classList.add('hidden');\n    $('composerBar').classList.add('hidden');\n    $('unpairBtn').classList.add('hidden');\n    $('iosHelpBtn').classList.add('hidden');\n    $('iosHelpCard').classList.add('hidden');\n    setStatus('err', 'Not paired');\n    measureChrome();\n  }\n\n  function enterFeed() {\n    syncSafariHash();\n    showBanner('');\n    $('pairScreen').classList.add('hidden');\n    $('feedScreen').classList.remove('hidden');\n    $('composerBar').classList.remove('hidden');\n    $('unpairBtn').classList.remove('hidden');\n    $('iosHelpBtn').classList.toggle('hidden', isStandalone);\n    measureChrome();\n    if (items.length) renderItems(true);\n    connectWs();\n  }\n\n  // === Decoding & Merging ===\n  async function decodeRow(row) {\n    if (!row || row.deleted || !row.enc_meta) return null;\n    try {\n      const m = await decryptJson(row.enc_meta);\n      return {\n        id: row.id,\n        kind: m.kind || 'note',\n        content: m.content || '',\n        title: m.title || null,\n        fileName: m.fileName || null,\n        fileSize: m.fileSize || null,\n        mimeType: m.mimeType || null,\n        senderName: m.senderName || 'Device',\n        pinned: !!row.pinned,\n        createdAt: m.createdAt || row.created_at || Math.floor(Date.now() / 1000),\n        hasFile: !!row.has_file,\n      };\n    } catch (_) {\n      return null;\n    }\n  }\n\n  async function applySnapshot(seq, rows, full) {\n    const newSeq = Number(seq || 0);\n    if (newSeq > lastSeq) lastSeq = newSeq;\n    const list = Array.isArray(rows) ? rows : [];\n    if (full) {\n      const decoded = (await Promise.all(list.map(decodeRow))).filter(Boolean);\n      const pending = items.filter(x => String(x.id || '').startsWith('tmp_'));\n      items = [...pending, ...decoded];\n      saveCache();\n      renderItems(true);\n      return;\n    }\n    if (!list.length) return;\n    let changed = false;\n    const deletedIds = new Set();\n    const toDecode = [];\n    for (const r of list) {\n      if (r.deleted) deletedIds.add(r.id);\n      else toDecode.push(r);\n    }\n    if (deletedIds.size) {\n      const prevLen = items.length;\n      items = items.filter(i => !deletedIds.has(i.id));\n      if (items.length !== prevLen) changed = true;\n    }\n    if (toDecode.length) {\n      const decoded = (await Promise.all(toDecode.map(decodeRow))).filter(Boolean);\n      if (decoded.length) {\n        const byId = new Map(items.map(i => [i.id, i]));\n        for (const it of decoded) byId.set(it.id, it);\n        items = Array.from(byId.values());\n        changed = true;\n      }\n    }\n    if (changed) {\n      saveCache();\n      renderItems(true);\n    }\n  }\n\n  // === Lazy Image Loader & File Download Helper ===\n  const decryptedBlobs = new Map();\n  const MAX_FLOW_UPLOAD_MB = 100;\n  const FLOW_UPLOAD_CHUNK_BYTES = 1024 * 1024; // 1 MB chunks (well below Cloudflare DO 2 MB SQLite row limit)\n\n  async function fetchDecryptedBlob(id, mimeType) {\n    if (decryptedBlobs.has(id)) return decryptedBlobs.get(id);\n    if (!hasCreds()) return null;\n    const url = `/r/${encodeURIComponent(cloudCreds.room)}/files/${encodeURIComponent(id)}?auth=${encodeURIComponent(cloudCreds.auth)}`;\n    const res = await fetch(url);\n    if (!res.ok) return null;\n    const plain = await decryptBytes(new Uint8Array(await res.arrayBuffer()));\n    const blob = new Blob([plain], { type: mimeType || 'application/octet-stream' });\n    decryptedBlobs.set(id, blob);\n    return blob;\n  }\n\n  async function fetchBlobUrl(id, mimeType) {\n    if (decryptedBlobUrls.has(id)) return decryptedBlobUrls.get(id);\n    const blob = await fetchDecryptedBlob(id, mimeType);\n    if (!blob) return '';\n    const objUrl = URL.createObjectURL(blob);\n    decryptedBlobUrls.set(id, objUrl);\n    return objUrl;\n  }\n\n  async function downloadFlowBlob(id, fileName, mimeType, triggerBtn) {\n    const safeName = fileName || 'file';\n    const prevText = triggerBtn ? triggerBtn.textContent : '';\n    const wasCached = decryptedBlobs.has(id);\n    if (triggerBtn) {\n      triggerBtn.disabled = true;\n      triggerBtn.textContent = 'Downloading...';\n    }\n    try {\n      const blob = await fetchDecryptedBlob(id, mimeType);\n      if (!blob) {\n        showBanner('Could not download file from relay.');\n        return;\n      }\n      const isIOS = /iPad|iPhone|iPod/i.test(navigator.userAgent || '') ||\n        (navigator.platform === 'MacIntel' && navigator.maxTouchPoints > 1);\n      if (isIOS && typeof navigator.share === 'function' && typeof File === 'function') {\n        try {\n          const shareFile = new File([blob], safeName, { type: mimeType || blob.type || 'application/octet-stream' });\n          if (!navigator.canShare || navigator.canShare({ files: [shareFile] })) {\n            await navigator.share({ files: [shareFile], title: safeName });\n            showBanner('');\n            return;\n          }\n        } catch (shareErr) {\n          if (shareErr && shareErr.name === 'AbortError') return;\n          if (!wasCached && shareErr && shareErr.name === 'NotAllowedError') {\n            showBanner('File ready \u2014 tap Download once more to save via iOS Share Sheet.', true);\n            return;\n          }\n        }\n      }\n      // Force download instead of opening inline using application/octet-stream\n      const dlBlob = new Blob([blob], { type: 'application/octet-stream' });\n      const dlUrl = URL.createObjectURL(dlBlob);\n      const a = document.createElement('a');\n      a.href = dlUrl;\n      a.download = safeName;\n      a.rel = 'noopener';\n      document.body.appendChild(a);\n      a.click();\n      a.remove();\n      setTimeout(() => { try { URL.revokeObjectURL(dlUrl); } catch (_) {} }, 15000);\n      showBanner('');\n    } catch (err) {\n      showBanner(err && err.message ? err.message : 'Download failed.');\n    } finally {\n      if (triggerBtn) {\n        triggerBtn.disabled = false;\n        triggerBtn.textContent = prevText || 'Download';\n      }\n    }\n  }\n\n  function pumpImgQueue() {\n    while (activeImgFetches < MAX_IMG_CONCURRENCY && imgQueue.length) {\n      const job = imgQueue.shift();\n      activeImgFetches++;\n      fetchBlobUrl(job.id, job.mime).then((u) => {\n        if (u && job.img.isConnected) {\n          job.img.src = u;\n          const a = job.img.closest('a');\n          if (a) a.href = u;\n        }\n      }).catch(() => {}).finally(() => {\n        inFlightImgIds.delete(job.id);\n        activeImgFetches--;\n        pumpImgQueue();\n      });\n    }\n  }\n\n  const imgObserver = typeof IntersectionObserver !== 'undefined'\n    ? new IntersectionObserver((entries) => {\n        for (const en of entries) {\n          if (!en.isIntersecting) continue;\n          const img = en.target;\n          imgObserver.unobserve(img);\n          const id = img.getAttribute('data-cloud-img');\n          const mime = img.getAttribute('data-cloud-mime') || 'image/jpeg';\n          if (!id || inFlightImgIds.has(id)) continue;\n          img.removeAttribute('data-cloud-img');\n          if (decryptedBlobUrls.has(id)) {\n            const u = decryptedBlobUrls.get(id);\n            img.src = u;\n            const a = img.closest('a');\n            if (a) a.href = u;\n          } else {\n            inFlightImgIds.add(id);\n            imgQueue.push({ id, mime, img });\n            pumpImgQueue();\n          }\n        }\n      }, { root: $('feedScreen'), rootMargin: '260px' })\n    : null;\n\n  // === HTTP Fallback ===\n  async function fetchCloudItemsHttp(forceFull = false) {\n    if (!hasCreds()) return false;\n    const sinceParam = (!forceFull && lastSeq > 0 && items.length > 0) ? lastSeq : 0;\n    const ctrl = typeof AbortController !== 'undefined' ? new AbortController() : null;\n    const timer = ctrl ? setTimeout(() => ctrl.abort(), 9000) : null;\n    try {\n      const res = await fetch(`/r/${encodeURIComponent(cloudCreds.room)}/items?since=${sinceParam}`, {\n        headers: { 'X-Flow-Auth': cloudCreds.auth },\n        cache: 'no-store',\n        signal: ctrl ? ctrl.signal : undefined,\n      });\n      if (timer) clearTimeout(timer);\n      if (res.status === 401 || res.status === 403) {\n        showBanner('Pairing key mismatch \u2014 re-scan the QR code in Velo Flow.');\n        return false;\n      }\n      if (!res.ok) return false;\n      const data = await res.json();\n      await applySnapshot(data.seq, data.items, sinceParam === 0);\n      showBanner('');\n      return true;\n    } catch (_) {\n      if (timer) clearTimeout(timer);\n      return false;\n    }\n  }\n\n  // === WebSocket-First Connection ===\n  function connectWs() {\n    if (!hasCreds()) return;\n    clearTimeout(reconnectTimer);\n    clearTimeout(httpFallbackTimer);\n    if (ws) {\n      try { ws.onopen = ws.onclose = ws.onerror = ws.onmessage = null; ws.close(); } catch (_) {}\n      ws = null;\n    }\n    if (wsPingIv) { clearInterval(wsPingIv); wsPingIv = null; }\n\n    setStatus('connecting', 'Connecting');\n    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';\n    const sinceParam = (lastSeq > 0 && items.length > 0) ? lastSeq : 0;\n    const wsUrl = `${proto}//${location.host}/r/${encodeURIComponent(cloudCreds.room)}/ws?auth=${encodeURIComponent(cloudCreds.auth)}&since=${sinceParam}`;\n\n    let sock;\n    try {\n      sock = new WebSocket(wsUrl);\n    } catch (_) {\n      scheduleReconnect();\n      return;\n    }\n    ws = sock;\n\n    httpFallbackTimer = setTimeout(() => {\n      if (ws === sock && sock.readyState !== WebSocket.OPEN) {\n        fetchCloudItemsHttp(false);\n      }\n    }, 3200);\n\n    sock.onopen = () => {\n      if (ws !== sock) return;\n      clearTimeout(httpFallbackTimer);\n      reconnectAttempts = 0;\n      setStatus('live', 'Live');\n      showBanner('');\n      wsPingIv = setInterval(() => {\n        if (ws === sock && sock.readyState === WebSocket.OPEN) {\n          try { sock.send('ping'); } catch (_) {}\n        }\n      }, 25000);\n    };\n\n    sock.onerror = () => {\n      try { sock.close(); } catch (_) {}\n    };\n\n    sock.onclose = () => {\n      if (ws !== sock) return;\n      if (wsPingIv) { clearInterval(wsPingIv); wsPingIv = null; }\n      setStatus('err', 'Offline');\n      scheduleReconnect();\n    };\n\n    sock.onmessage = async (ev) => {\n      if (ws !== sock || ev.data === 'pong') return;\n      try {\n        const msg = JSON.parse(ev.data);\n        if (msg.event === 'snapshot') {\n          await applySnapshot(msg.seq, msg.items, !!msg.full);\n        } else if (msg.event === 'ack' && msg.id) {\n          if (msg.seq > lastSeq) lastSeq = msg.seq;\n          const resolver = pendingAcks.get(msg.id);\n          if (resolver) { pendingAcks.delete(msg.id); resolver(true); }\n        } else if (msg.event === 'update' && msg.item) {\n          if (msg.seq > lastSeq) lastSeq = msg.seq;\n          const it = await decodeRow(msg.item);\n          if (it) {\n            items = [it, ...items.filter(x => x.id !== it.id && x.id !== 'tmp_' + it.id)];\n            saveCache();\n            renderItems(true);\n          }\n        } else if (msg.event === 'delete' && msg.id) {\n          if (msg.seq > lastSeq) lastSeq = msg.seq;\n          items = items.filter(i => i.id !== msg.id);\n          saveCache();\n          renderItems(false);\n        } else if (msg.event === 'pin' && msg.id) {\n          if (msg.seq > lastSeq) lastSeq = msg.seq;\n          items = items.map(i => i.id === msg.id ? { ...i, pinned: !!msg.pinned } : i);\n          saveCache();\n          renderItems(false);\n        } else if (msg.event === 'clear') {\n          if (msg.seq > lastSeq) lastSeq = msg.seq;\n          items = [];\n          saveCache();\n          renderItems(false);\n        }\n      } catch (_) {}\n    };\n  }\n\n  function scheduleReconnect() {\n    if (!hasCreds()) return;\n    reconnectAttempts++;\n    if (reconnectAttempts >= 2) {\n      showBanner('Offline \u2014 check internet connection or tap Retry.');\n    }\n    const delay = Math.min(6000, 1000 * reconnectAttempts);\n    clearTimeout(reconnectTimer);\n    reconnectTimer = setTimeout(() => {\n      if (document.visibilityState !== 'hidden') connectWs();\n    }, delay);\n  }\n\n  function handleResume() {\n    measureChrome();\n    scheduleViewportSync();\n    if (!hasCreds()) return;\n    if (!ws || ws.readyState !== WebSocket.OPEN) {\n      reconnectAttempts = 0;\n      connectWs();\n    } else {\n      try { ws.send(JSON.stringify({ action: 'sync', since: lastSeq })); } catch (_) { connectWs(); }\n    }\n  }\n  document.addEventListener('visibilitychange', () => { if (document.visibilityState === 'visible') handleResume(); });\n  window.addEventListener('pageshow', (e) => { if (e.persisted) handleResume(); });\n  window.addEventListener('online', handleResume);\n\n  // === Rendering ===\n  function esc(s) {\n    return String(s || '').replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;').replace(/\"/g,'&quot;').replace(/'/g,'&#39;');\n  }\n  function fmtSize(b) {\n    if (!b) return '';\n    if (b < 1024) return b + ' B';\n    if (b < 1048576) return (b / 1024).toFixed(1) + ' KB';\n    return (b / 1048576).toFixed(1) + ' MB';\n  }\n  function isFromMe(senderName) {\n    const s = String(senderName || '').trim().toLowerCase();\n    const me = String(myDeviceName || '').trim().toLowerCase();\n    if (!s) return false;\n    if (me && s === me) return true;\n    return /iphone|ipad|ios/.test(s) && /iPhone|iPad/.test(navigator.userAgent);\n  }\n\n  function renderItems(scrollDown) {\n    const el = $('itemsList');\n    if (!items.length) {\n      el.innerHTML = '<div class=\"empty\">No messages yet.<br/>Send a message, link, or photo below to sync with Velo.</div>';\n      return;\n    }\n    const ordered = [...items].sort((a, b) => (a.createdAt || 0) - (b.createdAt || 0));\n    el.innerHTML = ordered.map((it) => {\n      const mine = isFromMe(it.senderName);\n      const isPending = String(it.id || '').startsWith('tmp_');\n      const cachedUrl = it._localPreviewUrl || decryptedBlobUrls.get(it.id) || '';\n      const timeStr = isPending\n        ? (it._statusText || 'Sending...')\n        : new Date((it.createdAt || 0) * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });\n      const pinTag = it.pinned ? '<span class=\"chat-pin-tag\">Pinned</span>' : '';\n\n      let bubbleClass = 'chat-bubble';\n      let body = '';\n      if (it.kind === 'link' && /^https?:\\/\\//i.test(it.content || '')) {\n        body = `<a href=\"${esc(it.content)}\" target=\"_blank\" rel=\"noopener noreferrer\">${esc(it.title || it.content)}</a><div class=\"chat-link-sub\">${esc(it.content)}</div>`;\n      } else if (it.kind === 'image') {\n        bubbleClass += ' img-bubble';\n        const imgAttr = cachedUrl\n          ? `src=\"${esc(cachedUrl)}\"`\n          : `data-cloud-img=\"${esc(it.id)}\" data-cloud-mime=\"${esc(it.mimeType || 'image/jpeg')}\"`;\n        body = `<a href=\"${esc(cachedUrl || '#')}\" target=\"_blank\" rel=\"noopener noreferrer\"><img ${imgAttr} decoding=\"async\" alt=\"${esc(it.fileName || 'Photo')}\" /></a>`;\n      } else if (it.kind === 'file') {\n        const dlBtnHtml = !isPending\n          ? `<button type=\"button\" class=\"chat-dl-btn\" data-act=\"save\" data-id=\"${esc(it.id)}\">Download</button>`\n          : '';\n        body = `<div class=\"chat-file-row\"><div class=\"chat-file-info\"><div class=\"chat-file-name\">${esc(it.fileName || it.content)}</div><div class=\"chat-file-meta\">${fmtSize(it.fileSize)}</div></div>${dlBtnHtml}</div>`;\n      } else {\n        body = `<div class=\"chat-text\">${esc(it.content)}</div>`;\n      }\n\n      const showAct = activeActionRowId === it.id ? ' show-actions' : '';\n      const acts = !isPending\n        ? `<div class=\"chat-actions\">${it.kind === 'note' || it.kind === 'link' ? `<button type=\"button\" class=\"ghost\" data-act=\"copy\" data-id=\"${esc(it.id)}\">Copy</button>` : ''}${it.kind === 'file' || it.kind === 'image' ? `<button type=\"button\" class=\"ghost\" data-act=\"save\" data-id=\"${esc(it.id)}\">Download</button>` : ''}<button type=\"button\" class=\"ghost\" data-act=\"pin\" data-id=\"${esc(it.id)}\">${it.pinned ? 'Unpin' : 'Pin'}</button><button type=\"button\" class=\"danger\" data-act=\"del\" data-id=\"${esc(it.id)}\">Delete</button></div>`\n        : '';\n      return `<div class=\"chat-row ${mine ? 'mine' : ''}${isPending ? ' pending' : ''}${showAct}\" data-row-id=\"${esc(it.id)}\">${!mine ? `<div class=\"chat-sender\">${esc(it.senderName)}</div>` : ''}<div class=\"${bubbleClass}\">${body}<div class=\"chat-time\">${pinTag}<span class=\"chat-time-txt\">${esc(timeStr)}</span></div></div>${acts}</div>`;\n    }).join('');\n\n    if (scrollDown) scrollToBottom();\n\n    el.querySelectorAll('img[data-cloud-img]').forEach((im) => {\n      if (imgObserver) imgObserver.observe(im);\n      else {\n        const id = im.getAttribute('data-cloud-img');\n        const mime = im.getAttribute('data-cloud-mime') || 'image/jpeg';\n        im.removeAttribute('data-cloud-img');\n        if (id && !inFlightImgIds.has(id)) {\n          inFlightImgIds.add(id);\n          imgQueue.push({ id, mime, img: im });\n          pumpImgQueue();\n        }\n      }\n    });\n  }\n\n  // === Item Actions & Clean Tap-Off Keyboard Dismiss ===\n  async function copyItem(id, btn) {\n    const it = items.find(x => x.id === id);\n    if (!it) return;\n    const txt = it.content || '';\n    try {\n      if (navigator.clipboard && window.isSecureContext) await navigator.clipboard.writeText(txt);\n      else {\n        const ta = document.createElement('textarea');\n        ta.value = txt; ta.style.position = 'fixed'; ta.style.opacity = '0';\n        document.body.appendChild(ta); ta.focus(); ta.select(); document.execCommand('copy'); ta.remove();\n      }\n      if (btn) { const prev = btn.textContent; btn.textContent = 'Copied'; setTimeout(() => btn.textContent = prev, 1100); }\n    } catch (_) {}\n  }\n\n  async function pinItem(id) {\n    if (ws && ws.readyState === WebSocket.OPEN) {\n      try { ws.send(JSON.stringify({ action: 'pin', id })); return; } catch (_) {}\n    }\n    try {\n      await fetch(`/r/${encodeURIComponent(cloudCreds.room)}/items/${encodeURIComponent(id)}/pin`, {\n        method: 'POST', headers: { 'X-Flow-Auth': cloudCreds.auth }\n      });\n    } catch (_) { showBanner('Could not pin message right now.'); }\n  }\n\n  async function delItem(id) {\n    items = items.filter(i => i.id !== id);\n    saveCache();\n    renderItems(false);\n    if (ws && ws.readyState === WebSocket.OPEN) {\n      try { ws.send(JSON.stringify({ action: 'delete', id })); return; } catch (_) {}\n    }\n    try {\n      await fetch(`/r/${encodeURIComponent(cloudCreds.room)}/items/${encodeURIComponent(id)}`, {\n        method: 'DELETE', headers: { 'X-Flow-Auth': cloudCreds.auth }\n      });\n    } catch (_) { showBanner('Could not delete message right now.'); }\n  }\n\n  $('feedScreen').addEventListener('click', (e) => {\n    if (document.activeElement === $('msgInput') || isKbOpen) {\n      if (!e.target.closest('a, button')) {\n        dismissKeyboardSmoothly();\n      }\n    }\n  });\n\n  $('itemsList').addEventListener('click', async (e) => {\n    if (document.activeElement === $('msgInput') || isKbOpen) {\n      if (!e.target.closest('a, button')) {\n        dismissKeyboardSmoothly();\n        return;\n      }\n    }\n    const dl = e.target.closest('a[data-cloud-dl]');\n    if (dl) {\n      e.preventDefault();\n      await downloadFlowBlob(\n        dl.getAttribute('data-cloud-dl'),\n        dl.getAttribute('data-dl-name') || 'file',\n        dl.getAttribute('data-dl-mime') || 'application/octet-stream',\n        null\n      );\n      return;\n    }\n    const btn = e.target.closest('button[data-act]');\n    if (btn) {\n      const { act, id } = btn.dataset;\n      if (act === 'copy') copyItem(id, btn);\n      else if (act === 'pin') pinItem(id);\n      else if (act === 'del') delItem(id);\n      else if (act === 'save') {\n        const it = items.find(x => x.id === id);\n        if (it) {\n          await downloadFlowBlob(\n            id,\n            it.fileName || (it.kind === 'image' ? 'photo.jpg' : 'file'),\n            it.mimeType || 'application/octet-stream',\n            btn\n          );\n        }\n      }\n      return;\n    }\n    if (e.target.closest('a')) return;\n    const row = e.target.closest('.chat-row');\n    if (row) {\n      const id = row.dataset.rowId;\n      activeActionRowId = activeActionRowId === id ? null : id;\n      $('itemsList').querySelectorAll('.chat-row').forEach((r) => {\n        r.classList.toggle('show-actions', r.dataset.rowId === activeActionRowId);\n      });\n    }\n  });\n\n  // === Fast Send (WebSocket-First + HTTP Timeout Fallback) ===\n  function sendViaWs(payload, timeoutMs = 4000) {\n    return new Promise((resolve) => {\n      if (!ws || ws.readyState !== WebSocket.OPEN) { resolve(false); return; }\n      const timer = setTimeout(() => { pendingAcks.delete(payload.id); resolve(false); }, timeoutMs);\n      pendingAcks.set(payload.id, () => { clearTimeout(timer); resolve(true); });\n      try {\n        ws.send(JSON.stringify({ action: 'post', ...payload }));\n      } catch (_) {\n        clearTimeout(timer);\n        pendingAcks.delete(payload.id);\n        resolve(false);\n      }\n    });\n  }\n\n  async function postItemHttp(payload, timeoutMs = 10000) {\n    const ctrl = typeof AbortController !== 'undefined' ? new AbortController() : null;\n    const timer = ctrl ? setTimeout(() => ctrl.abort(), timeoutMs) : null;\n    try {\n      const res = await fetch(`/r/${encodeURIComponent(cloudCreds.room)}/items`, {\n        method: 'POST',\n        headers: { 'Content-Type': 'application/json', 'X-Flow-Auth': cloudCreds.auth },\n        body: JSON.stringify(payload),\n        signal: ctrl ? ctrl.signal : undefined,\n      });\n      if (timer) clearTimeout(timer);\n      if (!res.ok) throw new Error('HTTP ' + res.status);\n      const data = await res.json().catch(() => ({}));\n      if (data.seq && data.seq > lastSeq) lastSeq = data.seq;\n      return true;\n    } catch (e) {\n      if (timer) clearTimeout(timer);\n      throw e;\n    }\n  }\n\n  async function sendText() {\n    const input = $('msgInput');\n    const val = input.value.trim();\n    if (!val || !hasCreds()) return;\n    input.value = '';\n    input.style.height = 'auto';\n    measureChrome();\n\n    const nowSec = Math.floor(Date.now() / 1000);\n    const realId = crypto.randomUUID ? crypto.randomUUID() : ('m_' + Date.now() + '_' + Math.random().toString(36).slice(2, 8));\n    const tmpId = 'tmp_' + realId;\n    const kind = /^https?:\\/\\//i.test(val) ? 'link' : 'note';\n    items = [{ id: tmpId, kind, content: val, senderName: myDeviceName, pinned: false, createdAt: nowSec, _statusText: 'Sending...' }, ...items];\n    renderItems(true);\n\n    try {\n      const encMeta = await encryptJson({ kind, content: val, title: null, senderName: myDeviceName, createdAt: nowSec });\n      const payload = { id: realId, created_at: nowSec, pinned: false, enc_meta: encMeta, has_file: false };\n      let ok = await sendViaWs(payload, 3500);\n      if (!ok) {\n        await postItemHttp(payload, 10000);\n      }\n      const finalItem = { id: realId, kind, content: val, senderName: myDeviceName, pinned: false, createdAt: nowSec };\n      items = [finalItem, ...items.filter(i => i.id !== tmpId && i.id !== realId)];\n      saveCache();\n      renderItems(true);\n      showBanner('');\n    } catch (err) {\n      items = items.filter(i => i.id !== tmpId);\n      input.value = val;\n      renderItems(false);\n      showBanner('Send failed (' + (err && err.message ? err.message : 'network timeout') + ') \u2014 tap Retry.');\n    }\n  }\n\n  // === Photo Compression & File Upload ===\n  async function optimizeFile(file) {\n    const name = file.name || 'photo.jpg';\n    const isImg = /^image\\//i.test(file.type || '') || /\\.(jpe?g|png|webp|heic|heif)$/i.test(name);\n    const isGif = /gif/i.test(file.type || '') || /\\.gif$/i.test(name);\n    if (!isImg || isGif || file.size <= 400 * 1024) {\n      return { blob: file, name, mime: file.type || 'application/octet-stream', isImg };\n    }\n    try {\n      const bmp = typeof createImageBitmap === 'function' ? await createImageBitmap(file).catch(() => null) : null;\n      let w = 0, h = 0, src = bmp;\n      if (bmp) { w = bmp.width; h = bmp.height; }\n      else {\n        const img = await new Promise((resolve, reject) => {\n          const u = URL.createObjectURL(file);\n          const im = new Image();\n          im.onload = () => { URL.revokeObjectURL(u); resolve(im); };\n          im.onerror = (e) => { URL.revokeObjectURL(u); reject(e); };\n          im.src = u;\n        });\n        w = img.naturalWidth; h = img.naturalHeight; src = img;\n      }\n      const scale = Math.min(1, 1600 / Math.max(w || 1, h || 1));\n      const canvas = document.createElement('canvas');\n      canvas.width = Math.max(1, Math.round(w * scale));\n      canvas.height = Math.max(1, Math.round(h * scale));\n      canvas.getContext('2d').drawImage(src, 0, 0, canvas.width, canvas.height);\n      if (bmp && bmp.close) bmp.close();\n      const outBlob = await new Promise((resolve) => canvas.toBlob(resolve, 'image/jpeg', 0.82));\n      if (outBlob && outBlob.size > 0 && outBlob.size < file.size) {\n        return { blob: outBlob, name: name.replace(/\\.(heic|heif|png|webp)$/i, '.jpg'), mime: 'image/jpeg', isImg: true };\n      }\n    } catch (_) {}\n    return { blob: file, name, mime: file.type || 'image/jpeg', isImg: true };\n  }\n\n  function xhrPut(url, body, headers, onProgress, timeoutMs = 60000) {\n    return new Promise((resolve, reject) => {\n      const xhr = new XMLHttpRequest();\n      xhr.open('PUT', url, true);\n      xhr.timeout = timeoutMs;\n      for (const [k, v] of Object.entries(headers || {})) xhr.setRequestHeader(k, v);\n      if (xhr.upload && onProgress) {\n        xhr.upload.onprogress = (ev) => {\n          if (ev.lengthComputable && ev.total > 0) onProgress(ev.loaded, ev.total);\n        };\n      }\n      xhr.onload = () => resolve({ status: xhr.status, ok: xhr.status >= 200 && xhr.status < 300, text: xhr.responseText || '' });\n      xhr.onerror = () => reject(new Error('Network error during upload'));\n      xhr.ontimeout = () => reject(new Error('Upload timed out'));\n      xhr.send(body);\n    });\n  }\n\n  async function uploadEncryptedFileChunked(fileId, encBytes, onProgressPct) {\n    const totalBytes = encBytes.byteLength;\n    const totalChunks = Math.max(1, Math.ceil(totalBytes / FLOW_UPLOAD_CHUNK_BYTES));\n    const room = encodeURIComponent(cloudCreds.room);\n    const fid = encodeURIComponent(fileId);\n    const headers = { 'X-Flow-Auth': cloudCreds.auth, 'Content-Type': 'application/octet-stream' };\n\n    for (let idx = 0; idx < totalChunks; idx++) {\n      const start = idx * FLOW_UPLOAD_CHUNK_BYTES;\n      const end = Math.min(totalBytes, start + FLOW_UPLOAD_CHUNK_BYTES);\n      const slice = encBytes.subarray(start, end);\n      const url = `/r/${room}/files/${fid}/chunks/${idx}`;\n\n      let uploaded = false;\n      let lastErr = null;\n      for (let attempt = 0; attempt < 3; attempt++) {\n        try {\n          const res = await xhrPut(\n            url,\n            slice,\n            headers,\n            (loaded) => {\n              if (onProgressPct && totalBytes > 0) {\n                const overall = Math.min(99, Math.round(((start + loaded) / totalBytes) * 100));\n                onProgressPct(overall);\n              }\n            },\n            60000\n          );\n          if (res.ok) {\n            uploaded = true;\n            break;\n          }\n          lastErr = new Error(res.text ? `Upload HTTP ${res.status}: ${res.text}` : `File upload HTTP ${res.status}`);\n          if (res.status >= 400 && res.status < 500 && res.status !== 408 && res.status !== 429) break;\n        } catch (e) {\n          lastErr = e;\n        }\n        await new Promise((r) => setTimeout(r, 700 * (attempt + 1)));\n      }\n      if (!uploaded) throw lastErr || new Error('Chunk upload failed');\n      if (onProgressPct && totalBytes > 0) {\n        onProgressPct(Math.min(99, Math.round((end / totalBytes) * 100)));\n      }\n    }\n  }\n\n  function updatePendingStatus(tmpId, txt) {\n    const it = items.find(x => x.id === tmpId);\n    if (it) it._statusText = txt;\n    const row = document.querySelector(`.chat-row[data-row-id=\"${CSS.escape(tmpId)}\"] .chat-time-txt`);\n    if (row) row.textContent = txt;\n  }\n\n  async function handleFiles(fileList) {\n    scheduleViewportSync();\n    if (!fileList.length || !hasCreds()) return;\n\n    for (const rawFile of fileList) {\n      const nowSec = Math.floor(Date.now() / 1000);\n      const realId = crypto.randomUUID ? crypto.randomUUID() : ('f_' + Date.now() + '_' + Math.random().toString(36).slice(2, 8));\n      const tmpId = 'tmp_up_' + realId;\n      const isImgGuess = /^image\\//i.test(rawFile.type || '') || /\\.(png|jpe?g|gif|webp|heic|heif|avif)$/i.test(rawFile.name || '');\n      const previewUrl = isImgGuess ? URL.createObjectURL(rawFile) : '';\n\n      items = [{\n        id: tmpId, kind: isImgGuess ? 'image' : 'file', content: rawFile.name || 'Upload',\n        fileName: rawFile.name || 'Upload', fileSize: rawFile.size || 0,\n        senderName: myDeviceName, pinned: false, createdAt: nowSec,\n        _localPreviewUrl: previewUrl, _statusText: isImgGuess ? 'Optimizing...' : 'Encrypting...'\n      }, ...items];\n      renderItems(true);\n\n      try {\n        const opt = await optimizeFile(rawFile);\n        if (opt.blob.size > MAX_FLOW_UPLOAD_MB * 1024 * 1024) {\n          throw new Error(`File exceeds Flow limit of ${MAX_FLOW_UPLOAD_MB} MB`);\n        }\n        updatePendingStatus(tmpId, 'Encrypting...');\n        const encBlob = await encryptBytes(new Uint8Array(await opt.blob.arrayBuffer()));\n        updatePendingStatus(tmpId, 'Uploading 0%...');\n        await uploadEncryptedFileChunked(realId, encBlob, (pct) => {\n          updatePendingStatus(tmpId, `Uploading ${pct}%...`);\n        });\n\n        const kind = opt.isImg ? 'image' : 'file';\n        const encMeta = await encryptJson({\n          kind, content: opt.name, title: opt.name, fileName: opt.name,\n          fileSize: opt.blob.size, mimeType: opt.mime, senderName: myDeviceName, createdAt: nowSec\n        });\n        const payload = { id: realId, created_at: nowSec, pinned: false, enc_meta: encMeta, has_file: true };\n        let ok = await sendViaWs(payload, 3500);\n        if (!ok) await postItemHttp(payload, 10000);\n\n        decryptedBlobs.set(realId, opt.blob);\n        if (previewUrl) decryptedBlobUrls.set(realId, previewUrl);\n        const finalItem = {\n          id: realId, kind, content: opt.name, title: opt.name, fileName: opt.name,\n          fileSize: opt.blob.size, mimeType: opt.mime, senderName: myDeviceName,\n          pinned: false, createdAt: nowSec, hasFile: true\n        };\n        items = [finalItem, ...items.filter(i => i.id !== tmpId && i.id !== realId)];\n        saveCache();\n        renderItems(true);\n        showBanner('');\n      } catch (err) {\n        if (previewUrl) { try { URL.revokeObjectURL(previewUrl); } catch (_) {} }\n        items = items.filter(i => i.id !== tmpId);\n        renderItems(false);\n        showBanner(err && err.message ? err.message : 'Upload failed \u2014 tap Retry.');\n      }\n    }\n  }\n\n  $('nativeFileInput').addEventListener('change', (e) => {\n    const list = Array.from(e.target.files || []);\n    e.target.value = '';\n    handleFiles(list);\n  });\n\n  // === Wiring ===\n  $('sendBtn').addEventListener('mousedown', (e) => e.preventDefault());\n  $('sendBtn').onclick = sendText;\n  $('statusPill').onclick = () => { reconnectAttempts = 0; connectWs(); };\n  $('connRetryBtn').onclick = () => { reconnectAttempts = 0; connectWs(); };\n\n  $('msgInput').addEventListener('input', () => {\n    const ta = $('msgInput');\n    ta.style.height = 'auto';\n    ta.style.height = Math.min(ta.scrollHeight, 116) + 'px';\n    measureChrome();\n  });\n  $('msgInput').addEventListener('keydown', (e) => {\n    if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); sendText(); }\n  });\n\n  $('pairSubmit').onclick = () => {\n    $('pairErr').textContent = '';\n    const parsed = parsePairHash($('linkInput').value);\n    if (!parsed) {\n      $('pairErr').textContent = 'Invalid pairing link. Copy the full link from Velo Flow on your PC.';\n      return;\n    }\n    const dev = ($('deviceInput').value || '').trim();\n    if (dev) { myDeviceName = dev; try { localStorage.setItem(DEV_KEY, dev); } catch (_) {} }\n    cloudCreds = parsed;\n    cloudAesKey = null;\n    items = [];\n    lastSeq = 0;\n    try { localStorage.setItem(CLOUD_KEY, JSON.stringify(cloudCreds)); localStorage.removeItem(CACHE_KEY); } catch (_) {}\n    enterFeed();\n  };\n\n  $('iosHelpBtn').onclick = () => $('iosHelpCard').classList.toggle('hidden');\n  $('iosHelpClose').onclick = () => $('iosHelpCard').classList.add('hidden');\n  $('unpairBtn').onclick = () => {\n    localStorage.removeItem(CLOUD_KEY);\n    localStorage.removeItem(CACHE_KEY);\n    cloudCreds = null;\n    cloudAesKey = null;\n    items = [];\n    lastSeq = 0;\n    if (ws) { try { ws.close(); } catch (_) {} ws = null; }\n    try { history.replaceState(null, '', '/'); } catch (_) {}\n    enterPair();\n  };\n\n  // === Boot ===\n  const fromHash = parsePairHash(location.hash);\n  if (fromHash) {\n    const changed = !cloudCreds || cloudCreds.room !== fromHash.room || cloudCreds.key !== fromHash.key || cloudCreds.auth !== fromHash.auth;\n    cloudCreds = fromHash;\n    cloudAesKey = null;\n    try { localStorage.setItem(CLOUD_KEY, JSON.stringify(cloudCreds)); } catch (_) {}\n    if (changed) {\n      items = [];\n      lastSeq = 0;\n      try { localStorage.removeItem(CACHE_KEY); } catch (_) {}\n    }\n    enterFeed();\n  } else if (hasCreds()) {\n    enterFeed();\n  } else {\n    enterPair();\n  }\n})();\n</script>\n</body>\n</html>\n";

let cachedIconBytes = null;
function getIconBytes() {
  if (cachedIconBytes) return cachedIconBytes;
  const bin = atob(FLOW_ICON_B64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  cachedIconBytes = out;
  return out;
}

const SW_JS = `
const SHELL_CACHE = 'velo-flow-cloud-shell-v16';
const ICON_URLS = ['/icon-256.png', '/apple-touch-icon.png', '/favicon.ico'];

self.addEventListener('install', () => {
  self.skipWaiting();
});

self.addEventListener('activate', (e) => {
  e.waitUntil(
    caches.keys()
      .then((keys) => Promise.all(keys.filter((k) => k !== SHELL_CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim())
  );
});

self.addEventListener('fetch', (e) => {
  const req = e.request;
  if (req.method !== 'GET') return;
  const url = new URL(req.url);
  if (url.origin !== self.location.origin) return;
  if (url.pathname.startsWith('/r/') || url.pathname === '/health' || url.pathname.startsWith('/api/')) return;

  if (ICON_URLS.includes(url.pathname)) {
    e.respondWith(
      caches.open(SHELL_CACHE).then((cache) =>
        cache.match(url.pathname).then((cached) =>
          cached || fetch(req).then((resp) => {
            if (resp && resp.ok) cache.put(url.pathname, resp.clone()).catch(() => {});
            return resp;
          })
        )
      )
    );
    return;
  }

  if (url.pathname === '/') {
    // Network-first so UI updates always appear immediately; falls back to cache only if offline
    e.respondWith(
      caches.open(SHELL_CACHE).then((cache) =>
        fetch(new Request('/', { cache: 'no-cache' }))
          .then((resp) => {
            if (resp && resp.ok && resp.status === 200) {
              cache.put('/', resp.clone()).catch(() => {});
            }
            return resp;
          })
          .catch(() => cache.match('/').then((cached) => cached || new Response('Offline', { status: 503 })))
      )
    );
  }
});
`;

async function sha256Hex(str) {
  const buf = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(str));
  return Array.from(new Uint8Array(buf)).map((b) => b.toString(16).padStart(2, "0")).join("");
}

export class FlowRoom extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    this.sql = ctx.storage.sql;
    this._authHash = null;
    this._seq = null;
    this.sql.exec(`
      CREATE TABLE IF NOT EXISTS meta (k TEXT PRIMARY KEY, v TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS items (
        id TEXT PRIMARY KEY,
        seq INTEGER NOT NULL,
        created_at INTEGER NOT NULL,
        pinned INTEGER NOT NULL DEFAULT 0,
        deleted INTEGER NOT NULL DEFAULT 0,
        enc_meta TEXT NOT NULL,
        has_file INTEGER NOT NULL DEFAULT 0
      );
      CREATE INDEX IF NOT EXISTS idx_items_seq ON items(seq);
      CREATE TABLE IF NOT EXISTS blobs (
        id TEXT PRIMARY KEY,
        data BLOB NOT NULL
      );
      CREATE TABLE IF NOT EXISTS blob_chunks (
        id TEXT NOT NULL,
        idx INTEGER NOT NULL,
        data BLOB NOT NULL,
        PRIMARY KEY (id, idx)
      );
    `);
  }

  getMeta(k) {
    const cur = this.sql.exec("SELECT v FROM meta WHERE k = ?", k);
    for (const r of cur) return r.v;
    return null;
  }

  setMeta(k, v) {
    this.sql.exec("INSERT OR REPLACE INTO meta (k, v) VALUES (?, ?)", k, String(v));
  }

  curSeq() {
    if (this._seq === null) {
      this._seq = parseInt(this.getMeta("seq") || "0", 10);
    }
    return this._seq;
  }

  nextSeq() {
    const cur = this.curSeq() + 1;
    this._seq = cur;
    this.setMeta("seq", String(cur));
    return cur;
  }

  async checkAuth(req, url) {
    const raw = (req.headers.get("X-Flow-Auth") || url.searchParams.get("auth") || "").trim();
    if (!raw || raw.length < 16) return false;
    const h = await sha256Hex(raw);
    if (this._authHash === null) {
      this._authHash = this.getMeta("auth_hash") || "";
    }
    if (!this._authHash) {
      this._authHash = h;
      this.setMeta("auth_hash", h);
      return true;
    }
    return this._authHash === h;
  }

  listItems(since) {
    const rows = since > 0
      ? Array.from(this.sql.exec("SELECT id, seq, created_at, pinned, deleted, enc_meta, has_file FROM items WHERE seq > ? ORDER BY seq ASC LIMIT 120", since))
      : Array.from(this.sql.exec("SELECT id, seq, created_at, pinned, deleted, enc_meta, has_file FROM items WHERE deleted = 0 ORDER BY created_at DESC LIMIT 80"));
    return rows.map((r) => ({
      id: r.id,
      seq: r.seq,
      created_at: r.created_at,
      pinned: !!r.pinned,
      deleted: !!r.deleted,
      enc_meta: r.enc_meta,
      has_file: !!r.has_file,
    }));
  }

  insertItem(body) {
    const id = String(body.id || crypto.randomUUID()).slice(0, 80);
    const createdAt = Number(body.created_at) || Math.floor(Date.now() / 1000);
    const pinned = body.pinned ? 1 : 0;
    const encMeta = String(body.enc_meta || "");
    const hasFile = body.has_file ? 1 : 0;
    if (!encMeta || encMeta.length > 65536) return null;
    const seq = this.nextSeq();
    this.sql.exec(
      "INSERT OR REPLACE INTO items (id, seq, created_at, pinned, deleted, enc_meta, has_file) VALUES (?, ?, ?, ?, 0, ?, ?)",
      id, seq, createdAt, pinned, encMeta, hasFile
    );
    if (seq % 10 === 0) this.pruneOldItems();
    const item = { id, seq, created_at: createdAt, pinned: !!pinned, deleted: false, enc_meta: encMeta, has_file: !!hasFile };
    this.broadcast({ event: "update", seq, item });
    return { seq, item };
  }

  togglePin(id) {
    const rows = Array.from(this.sql.exec("SELECT pinned FROM items WHERE id = ? AND deleted = 0", id));
    if (!rows.length) return null;
    const nextPin = rows[0].pinned ? 0 : 1;
    const seq = this.nextSeq();
    this.sql.exec("UPDATE items SET pinned = ?, seq = ? WHERE id = ?", nextPin, seq, id);
    this.broadcast({ event: "pin", seq, id, pinned: !!nextPin });
    return { seq, pinned: !!nextPin };
  }

  deleteItem(id) {
    const seq = this.nextSeq();
    this.sql.exec("UPDATE items SET deleted = 1, seq = ? WHERE id = ?", seq, id);
    this.sql.exec("DELETE FROM blobs WHERE id = ?", id);
    this.sql.exec("DELETE FROM blob_chunks WHERE id = ?", id);
    this.broadcast({ event: "delete", seq, id });
    return seq;
  }

  clearItems() {
    const seq = this.nextSeq();
    this.sql.exec("UPDATE items SET deleted = 1, seq = ? WHERE deleted = 0", seq);
    this.sql.exec("DELETE FROM blobs");
    this.sql.exec("DELETE FROM blob_chunks");
    this.broadcast({ event: "clear", seq });
    return seq;
  }

  broadcast(payloadObj) {
    const msg = JSON.stringify(payloadObj);
    for (const sock of this.ctx.getWebSockets()) {
      try { sock.send(msg); } catch (_) {
        try { sock.close(); } catch (_) {}
      }
    }
  }

  pruneOldItems() {
    const rows = Array.from(this.sql.exec("SELECT id FROM items WHERE deleted = 0 ORDER BY created_at DESC LIMIT -1 OFFSET 80"));
    for (const r of rows) {
      this.sql.exec("DELETE FROM blobs WHERE id = ?", r.id);
      this.sql.exec("DELETE FROM blob_chunks WHERE id = ?", r.id);
      this.sql.exec("DELETE FROM items WHERE id = ?", r.id);
    }
  }

  webSocketMessage(ws, message) {
    if (message === "ping") {
      try { ws.send("pong"); } catch (_) {}
      return;
    }
    if (typeof message !== "string") return;
    let cmd;
    try { cmd = JSON.parse(message); } catch (_) { return; }
    if (!cmd || typeof cmd !== "object") return;

    if (cmd.action === "sync") {
      const since = parseInt(cmd.since || "0", 10) || 0;
      const items = this.listItems(since);
      try { ws.send(JSON.stringify({ event: "snapshot", seq: this.curSeq(), full: since <= 0, items })); } catch (_) {}
    } else if (cmd.action === "post") {
      const res = this.insertItem(cmd);
      if (res) {
        try { ws.send(JSON.stringify({ event: "ack", id: res.item.id, seq: res.seq })); } catch (_) {}
      }
    } else if (cmd.action === "pin" && cmd.id) {
      this.togglePin(String(cmd.id));
    } else if (cmd.action === "delete" && cmd.id) {
      this.deleteItem(String(cmd.id));
    } else if (cmd.action === "clear") {
      this.clearItems();
    }
  }

  webSocketClose(ws) {
    try { ws.close(); } catch (_) {}
  }

  webSocketError(ws) {
    try { ws.close(); } catch (_) {}
  }

  async fetch(req) {
    const url = new URL(req.url);
    const ok = await this.checkAuth(req, url);
    if (!ok) return new Response("Unauthorized", { status: 401 });

    const parts = url.pathname.split("/").filter(Boolean);
    const sub = parts.slice(2);

    if (sub[0] === "ws" && req.headers.get("Upgrade") === "websocket") {
      const pair = new WebSocketPair();
      const [client, server] = Object.values(pair);
      this.ctx.acceptWebSocket(server);
      const since = parseInt(url.searchParams.get("since") || "0", 10) || 0;
      const items = this.listItems(since);
      try {
        server.send(JSON.stringify({ event: "snapshot", seq: this.curSeq(), full: since <= 0, items }));
      } catch (_) {}
      return new Response(null, { status: 101, webSocket: client });
    }

    if (sub[0] === "items" && sub.length === 1 && req.method === "GET") {
      const since = parseInt(url.searchParams.get("since") || "0", 10) || 0;
      const items = this.listItems(since);
      return Response.json({ seq: this.curSeq(), items }, { headers: { "Cache-Control": "no-store" } });
    }

    if (sub[0] === "items" && sub.length === 1 && req.method === "POST") {
      const body = await req.json();
      const res = this.insertItem(body);
      if (!res) return new Response("Invalid metadata", { status: 400 });
      return Response.json({ ok: true, seq: res.seq, item: res.item }, { status: 201, headers: { "Cache-Control": "no-store" } });
    }

    if (sub[0] === "items" && sub.length === 3 && sub[2] === "pin" && req.method === "POST") {
      const res = this.togglePin(decodeURIComponent(sub[1]));
      if (!res) return new Response("Not found", { status: 404 });
      return Response.json({ ok: true, seq: res.seq, pinned: res.pinned }, { headers: { "Cache-Control": "no-store" } });
    }

    if (sub[0] === "items" && sub.length === 2 && req.method === "DELETE") {
      const seq = this.deleteItem(decodeURIComponent(sub[1]));
      return Response.json({ ok: true, seq }, { headers: { "Cache-Control": "no-store" } });
    }

    if (sub[0] === "clear" && req.method === "POST") {
      const seq = this.clearItems();
      return Response.json({ ok: true, seq }, { headers: { "Cache-Control": "no-store" } });
    }

    const MAX_FILE_BYTES = 100 * 1024 * 1024;
    const MAX_CHUNK_BYTES = 1536 * 1024; // 1.5 MB max per chunk (DO SQLite row limit is 2 MB)
    const SLICE_BYTES = 1024 * 1024;     // 1 MB chunk slices for legacy single-PUT uploads

    if (sub[0] === "files" && sub.length === 4 && sub[2] === "chunks" && req.method === "PUT") {
      const id = decodeURIComponent(sub[1]).slice(0, 80);
      const idx = parseInt(sub[3], 10);
      if (!Number.isInteger(idx) || idx < 0 || idx > 128) {
        return new Response("Invalid chunk index", { status: 400 });
      }
      const arr = new Uint8Array(await req.arrayBuffer());
      if (!arr.length || arr.length > MAX_CHUNK_BYTES) {
        return new Response("Chunk size must be between 1 byte and 1.5 MB", { status: 413 });
      }
      if (idx === 0) {
        this.sql.exec("DELETE FROM blobs WHERE id = ?", id);
        this.sql.exec("DELETE FROM blob_chunks WHERE id = ?", id);
      }
      const sumRows = Array.from(
        this.sql.exec("SELECT COALESCE(SUM(length(data)), 0) AS total FROM blob_chunks WHERE id = ? AND idx != ?", id, idx)
      );
      const existingBytes = Number(sumRows[0]?.total || 0);
      if (existingBytes + arr.length > MAX_FILE_BYTES + 1024 * 1024) {
        return new Response("File exceeds 100 MB limit", { status: 413 });
      }
      this.sql.exec("INSERT OR REPLACE INTO blob_chunks (id, idx, data) VALUES (?, ?, ?)", id, idx, arr);
      return Response.json({ ok: true, idx, size: arr.length }, { status: 201 });
    }

    if (sub[0] === "files" && sub.length === 2) {
      const id = decodeURIComponent(sub[1]).slice(0, 80);
      if (req.method === "PUT") {
        const arr = new Uint8Array(await req.arrayBuffer());
        if (!arr.length || arr.length > MAX_FILE_BYTES + 1024 * 1024) {
          return new Response("File size must be between 1 byte and 100 MB", { status: 413 });
        }
        this.sql.exec("DELETE FROM blobs WHERE id = ?", id);
        this.sql.exec("DELETE FROM blob_chunks WHERE id = ?", id);
        let idx = 0;
        for (let off = 0; off < arr.length; off += SLICE_BYTES) {
          const slice = arr.subarray(off, Math.min(arr.length, off + SLICE_BYTES));
          this.sql.exec("INSERT INTO blob_chunks (id, idx, data) VALUES (?, ?, ?)", id, idx++, slice);
        }
        return Response.json({ ok: true, size: arr.length, chunks: idx }, { status: 201 });
      }
      if (req.method === "GET") {
        const idxRows = Array.from(
          this.sql.exec("SELECT idx, length(data) AS len FROM blob_chunks WHERE id = ? ORDER BY idx ASC", id)
        );
        if (idxRows.length > 0) {
          let totalLen = 0;
          const indices = [];
          for (const r of idxRows) {
            totalLen += Number(r.len || 0);
            indices.push(Number(r.idx));
          }
          const sql = this.sql;
          let pos = 0;
          const stream = new ReadableStream({
            pull(controller) {
              if (pos >= indices.length) {
                controller.close();
                return;
              }
              const chunkIdx = indices[pos++];
              const cRows = Array.from(sql.exec("SELECT data FROM blob_chunks WHERE id = ? AND idx = ?", id, chunkIdx));
              if (cRows.length && cRows[0].data) {
                const raw = cRows[0].data;
                controller.enqueue(raw instanceof Uint8Array ? raw : new Uint8Array(raw));
              }
            },
          });
          return new Response(stream, {
            headers: {
              "Content-Type": "application/octet-stream",
              "Content-Length": String(totalLen),
              "Cache-Control": "private, max-age=604800, immutable",
              "X-Content-Type-Options": "nosniff",
            },
          });
        }
        const rows = Array.from(this.sql.exec("SELECT data FROM blobs WHERE id = ?", id));
        if (!rows.length) return new Response("Not found", { status: 404 });
        return new Response(rows[0].data, {
          headers: {
            "Content-Type": "application/octet-stream",
            "Cache-Control": "private, max-age=604800, immutable",
            "X-Content-Type-Options": "nosniff",
          },
        });
      }
    }

    return new Response("Not found", { status: 404 });
  }
}

export default {
  async fetch(req, env) {
    const url = new URL(req.url);
    const path = url.pathname;

    if (path === "/health" || path === "/api/ping") {
      return Response.json({ ok: true, service: "velo-flow-relay", mode: "cloud-e2ee", uiVersion: "15" });
    }
    if (path === "/sw.js") {
      return new Response(SW_JS, {
        headers: {
          "Content-Type": "application/javascript; charset=utf-8",
          "Cache-Control": "no-store, no-cache, must-revalidate",
          "Service-Worker-Allowed": "/",
        },
      });
    }
    if (path === "/manifest.webmanifest") {
      // Deliberately omit start_url so iOS Safari Add-to-Home-Screen preserves the current URL including #cloud=...
      const manifest = {
        name: "Velo Flow",
        short_name: "Velo Flow",
        description: "End-to-end encrypted cross-device sync for Velo Browser",
        scope: "/",
        display: "standalone",
        background_color: "#0b0c10",
        theme_color: "#0b0c10",
        icons: [{ src: "/icon-256.png?v=16", sizes: "256x256", type: "image/png", purpose: "any maskable" }],
      };
      return new Response(JSON.stringify(manifest), {
        headers: {
          "Content-Type": "application/manifest+json; charset=utf-8",
          "Cache-Control": "public, max-age=3600",
        },
      });
    }
    if (path === "/icon-256.png" || path === "/apple-touch-icon.png" || path === "/favicon.ico") {
      return new Response(getIconBytes(), {
        headers: {
          "Content-Type": "image/png",
          "Cache-Control": "public, max-age=3600",
        },
      });
    }
    if (path === "/") {
      if (req.headers.get("If-None-Match") === PWA_ETAG) {
        return new Response(null, {
          status: 304,
          headers: { ETag: PWA_ETAG, "Cache-Control": "no-cache" },
        });
      }
      return new Response(PWA_HTML, {
        headers: {
          "Content-Type": "text/html; charset=utf-8",
          ETag: PWA_ETAG,
          "Cache-Control": "no-cache",
          "X-Content-Type-Options": "nosniff",
          "X-Frame-Options": "DENY",
        },
      });
    }
    if (path.startsWith("/r/")) {
      const parts = path.split("/").filter(Boolean);
      const room = parts[1];
      if (!room || room.length < 12 || room.length > 96) {
        return new Response("Invalid room", { status: 400 });
      }
      const id = env.FLOW_ROOM.idFromName(room);
      const stub = env.FLOW_ROOM.get(id);
      return stub.fetch(req);
    }
    return new Response("Not found", { status: 404 });
  },
};

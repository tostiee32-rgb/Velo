# Velo Browser

An ultra-lightweight, Chrome-inspired desktop browser built in **Rust + Tauri v2** (multi-webview architecture) with **built-in Velo Flow** cross-device sync (inspired by Opera GX Flow), **Velo Shield** ad/tracker blocking, **Memory Saver**, tab groups, vertical tabs, and full Windows + ChromeOS/Linux + macOS support.

## Why Rust + Tauri v2?
- **Tiny footprint:** Uses your OS's native web engine instead of bundling a 250 MB copy of Chromium:
  - **Windows:** WebView2 (real Chromium / Blink engine)
  - **ChromeOS (Crostini Linux) & Linux:** WebKitGTK 4.1 (`.deb` / `.AppImage`)
  - **macOS:** WKWebView (`.dmg`)
- **Zero frontend bloat:** Pure HTML5, CSS3, and ES2022 JavaScript — no React/Vue/Webpack overhead.
- **Native Rust backend:** Fast SQLite (WAL mode) persistence, embedded Axum WebSocket server for Velo Flow, and zero-allocation suffix domain blocking.

## Features
- **Chrome-Familiar Browsing:** Multi-webview tabs, drag-and-drop tab reordering, pinned tabs, color-coded collapsible Tab Groups, vertical sidebar tabs toggle (`Ctrl+Shift+B`), Incognito tabs (`Ctrl+Shift+N`), Reopen Closed Tab (`Ctrl+Shift+T`), Find in Page (`Ctrl+F`), Per-Domain Zoom (`Ctrl+`/`-`/`0`), DevTools (`F12`), and Session Restore (with lazy sleeping background tabs).
- **Smart Omnibox:** URL/IP auto-detection, live search suggestions, open-tab switching, bookmark/history matching, `chrome://` aliases, and built-in bang shortcuts (`!g`, `!ddg`, `!b`, `!br`, `!yt`, `!gh`, `!w`).
- **Velo Flow (Cross-Device Sync):**
  - Runs an embedded LAN HTTP + WebSocket hub right inside the Rust binary.
  - Pair any **iPhone, Android, Chromebook, or desktop browser** by scanning the QR code or entering the 6-digit code — no account or app install required.
  - Send and receive notes, links (with 1-click "Send Active Tab" and optional auto-open), photos (with inline preview), and files up to your configured MB limit.
- **Velo Shield:** Built-in ad, tracker, telemetry, and popunder blocker with cosmetic CSS hiding, per-site whitelist, custom blocklist, and HTTPS-Only mode.
- **Memory Saver:** Automatically sleeps idle background tabs to free RAM and enforces a configurable max live webview ceiling.
- **Bookmarks, History, Downloads & Userscripts:** Full `velo://bookmarks` (with Chrome `bookmarks.html` import & export), `velo://history`, `velo://downloads`, `velo://extensions` (built-in Dark Reader Lite, Video Speed Hotkeys, Clean Tracking URLs, Minimal Scrollbars + custom JS/CSS), and a complete multi-section `velo://settings` page with 6 themes.

## Building Locally

### Prerequisites
- Rust (stable toolchain via rustup)
- Node.js 20+ (for `@tauri-apps/cli`)
- **Windows:** WebView2 Runtime (pre-installed on Windows 10/11) + Visual Studio C++ Build Tools
- **Linux / ChromeOS (Crostini):**
  ```bash
  sudo apt-get update
  sudo apt-get install -y libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev patchelf
  ```

### Run & Build
```bash
npm install
npm run dev      # Run in development mode
npm run test     # Run Rust unit & Flow end-to-end tests
npm run build    # Build native release installer (.exe/.msi, .deb/.AppImage, .dmg)
```

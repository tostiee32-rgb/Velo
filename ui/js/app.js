(function () {
  const Api = window.LumaApi;
  const { esc, fmtSize, fmtTime, hostOf, fileToBase64 } = Api;
  const $ = (id) => document.getElementById(id);

  let browserState = {
    tabs: [],
    activeTabId: null,
    groups: [],
    closedTabsCount: 0,
    totalBlocked: 0,
    activeWebviewsCount: 0,
  };
  let settings = null;
  let bookmarks = [];
  let flowItems = [];
  let flowStatus = null;

  let flowDrawerOpen = false;
  let downloadsDrawerOpen = false;
  let geminiDrawerOpen = false;
  let flowPairVisible = false;
  let lastActiveTabId = '__init__';
  let suppressNextOmniFocusDropdown = false;
  let preservedSearchFocus = null;
  let pendingSearchRestore = null;
  let restoringSearchFocus = false;
  let windowHasOsFocus = true;
  let searchContextMenuAt = 0;
  const appBootAt = Date.now();
  let userInteractedOutsideOmni = false;
  let omniTypedQuery = '';
  let cachedLogins = [];
  let pendingSavePrompt = null;
  let updatePasswordKeyButton = () => {};

  function isSearchInputEl(el) {
    return !!(el && (el.id === 'omniboxInput' || el.id === 'ntpSearchInput'));
  }

  function hasSearchSelection(el) {
    return !!(
      isSearchInputEl(el) &&
      typeof el.selectionStart === 'number' &&
      typeof el.selectionEnd === 'number' &&
      el.selectionStart !== el.selectionEnd
    );
  }

  function deselectSearchInput(el, doBlur = false) {
    if (!isSearchInputEl(el)) return;
    try {
      el.setSelectionRange(0, 0);
      el.scrollLeft = 0;
    } catch (_) {}
    try {
      const sel = window.getSelection?.();
      if (sel && sel.rangeCount > 0) sel.removeAllRanges();
    } catch (_) {}
    if (doBlur && document.activeElement === el) {
      try {
        el.blur();
      } catch (_) {}
    }
  }

  function clearAllSearchSelections(doBlur = false) {
    deselectSearchInput($('omniboxInput'), doBlur);
    deselectSearchInput(document.getElementById('ntpSearchInput'), doBlur);
  }

  function searchWrapperFor(el) {
    if (!el) return null;
    if (el.id === 'omniboxInput') return $('omniboxWrap');
    if (el.id === 'ntpSearchInput') return el.closest('.ntp-search-box');
    return null;
  }

  function clearBlurredSearchVisuals() {
    document.querySelectorAll('.window-blurred-focus').forEach((w) => {
      w.classList.remove('window-blurred-focus');
    });
  }

  function captureSearchState(el) {
    if (!isSearchInputEl(el)) return null;
    return {
      id: el.id,
      start: typeof el.selectionStart === 'number' ? el.selectionStart : el.value.length,
      end: typeof el.selectionEnd === 'number' ? el.selectionEnd : el.value.length,
      dir: el.selectionDirection || 'none',
    };
  }

  function clearPreservedSearchFocus() {
    pendingSearchRestore = null;
    preservedSearchFocus = null;
    clearBlurredSearchVisuals();
    Api.setSearchBarFocused?.(false).catch(() => {});
  }

  function applyPendingSearchRestore() {
    if (!pendingSearchRestore) return;
    const saved = pendingSearchRestore;
    const target = document.getElementById(saved.id);
    if (!target || !document.hasFocus()) return;
    pendingSearchRestore = null;
    clearBlurredSearchVisuals();
    // If Chromium already kept the input focused across OS window blur, do not touch focus or selection
    if (document.activeElement === target) {
      return;
    }
    restoringSearchFocus = true;
    try {
      target.focus({ preventScroll: true });
      target.setSelectionRange(saved.start, saved.end, saved.dir);
    } catch (_) {}
    setTimeout(() => {
      restoringSearchFocus = false;
    }, 30);
  }
  let omniFetchSeq = 0;
  let lastSentInsetKey = '';
  let lastTabsRenderKey = '';
  let lastTabsStructKey = '';
  let installedExtensions = [];
  const faviconCache = new Map();
  const activeDownloadsById = new Map();
  let dlFlashTimer = null;
  let dlDotTimer = null;

  function clearDownloadDoneIndicator() {
    clearTimeout(dlFlashTimer);
    dlFlashTimer = null;
    clearTimeout(dlDotTimer);
    dlDotTimer = null;
    const dlBtn = $('downloadsBtn');
    if (dlBtn) dlBtn.classList.remove('dl-done-flash');
    const dlDot = $('downloadsActiveDot');
    if (dlDot && dlDot.classList.contains('done')) {
      dlDot.classList.remove('done');
      if (activeDownloadsById.size === 0) {
        dlDot.classList.add('hidden');
      }
    }
  }
  const decodedFaviconRefs = new Map();
  const FAV_LS_KEY = 'luma_fav_cache_v1';

  const BUNDLED_FAVICONS = {
    'youtube.com': 'assets/favicons/youtube.png',
    'm.youtube.com': 'assets/favicons/youtube.png',
    'music.youtube.com': 'assets/favicons/youtube.png',
    'youtu.be': 'assets/favicons/youtube.png',
    'gmail.com': 'assets/favicons/gmail.png',
    'mail.google.com': 'assets/favicons/gmail.png',
    'google.com': 'assets/favicons/google.png',
    'hyperbeam.com': 'assets/favicons/hyperbeam.png',
    'reddit.com': 'assets/favicons/reddit.png',
    'old.reddit.com': 'assets/favicons/reddit.png',
    'wikipedia.org': 'assets/favicons/wikipedia.png',
    'discord.com': 'assets/favicons/discord.png',
    'discord.gg': 'assets/favicons/discord.png',
    'spotify.com': 'assets/favicons/spotify.png',
    'open.spotify.com': 'assets/favicons/spotify.png',
    'netflix.com': 'assets/favicons/netflix.png',
    'steampowered.com': 'assets/favicons/steam.png',
    'store.steampowered.com': 'assets/favicons/steam.png',
    'steamcommunity.com': 'assets/favicons/steam.png',
    'x.com': 'assets/favicons/x.png',
    'twitter.com': 'assets/favicons/x.png',
    'gemini.google.com': 'assets/icons/gemini-on.png',
  };

  function normalizeFavHost(urlOrHost) {
    const raw = String(urlOrHost || '').trim();
    if (!raw || raw.startsWith('luma://')) return '';
    const h = raw.includes('://') ? hostOf(raw) : raw.split('/')[0].split(':')[0];
    return h.toLowerCase().replace(/^www\./, '').replace(/^\.+|\.+$/g, '');
  }

  function getBundledFavicon(urlOrHost) {
    const h = normalizeFavHost(urlOrHost);
    if (!h) return '';
    if (h === 'github.com' || h.endsWith('.github.com')) {
      const isLight = document.documentElement.getAttribute('data-theme') === 'light';
      return isLight ? 'assets/favicons/github-light.png' : 'assets/favicons/github.png';
    }
    if (BUNDLED_FAVICONS[h]) return BUNDLED_FAVICONS[h];
    if (h.endsWith('.hyperbeam.com')) return 'assets/favicons/hyperbeam.png';
    if (h.endsWith('.wikipedia.org')) return 'assets/favicons/wikipedia.png';
    return '';
  }

  // Hydrate custom user-site favicons synchronously BEFORE first render so shortcuts paint on frame 1!
  let lsFavSaveTimer = null;
  try {
    const rawLs = localStorage.getItem(FAV_LS_KEY);
    if (rawLs) {
      const obj = JSON.parse(rawLs);
      if (obj && typeof obj === 'object') {
        for (const [k, v] of Object.entries(obj)) {
          if (typeof v === 'string' && v.startsWith('data:image/') && !getBundledFavicon(k)) {
            faviconCache.set(k, v);
          }
        }
      }
    }
  } catch (_) {}

  function scheduleSaveFavLs() {
    if (lsFavSaveTimer) return;
    lsFavSaveTimer = setTimeout(() => {
      lsFavSaveTimer = null;
      try {
        const out = {};
        let n = 0;
        for (const [k, v] of faviconCache.entries()) {
          if (n >= 40) break;
          if (!getBundledFavicon(k) && typeof v === 'string' && v.startsWith('data:image/') && v.length <= 45000) {
            out[k] = v;
            n++;
          }
        }
        localStorage.setItem(FAV_LS_KEY, JSON.stringify(out));
      } catch (_) {}
    }, 350);
  }

  function rememberFavicon(host, dataUrl) {
    const h = normalizeFavHost(host);
    if (!h || !dataUrl || !dataUrl.startsWith('data:image/')) return;
    if (getBundledFavicon(h)) return;
    if (faviconCache.get(h) === dataUrl) return;
    faviconCache.set(h, dataUrl);
    scheduleSaveFavLs();
    try {
      const pre = new Image();
      pre.decoding = 'sync';
      pre.src = dataUrl;
      if (typeof pre.decode === 'function') pre.decode().catch(() => {});
      decodedFaviconRefs.set(h, pre);
    } catch (_) {}
  }

  function applyLiveFaviconToDom(host, dataUrl) {
    const h = normalizeFavHost(host);
    if (!h) return;
    const effective = getBundledFavicon(h) || dataUrl;
    if (!effective) return;
    document.querySelectorAll(`img[data-fav-host="${CSS.escape(h)}"]`).forEach((img) => {
      if (img.getAttribute('src') !== effective) img.src = effective;
      img.style.display = '';
      if (img.classList.contains('shortcut-logo')) {
        if (img.parentElement) img.parentElement.style.background = '';
        if (img.nextElementSibling && img.nextElementSibling.classList.contains('shortcut-fallback')) {
          img.nextElementSibling.style.display = 'none';
        }
      }
    });
  }

  function getCachedFavicon(urlOrHost) {
    const bundled = getBundledFavicon(urlOrHost);
    if (bundled) return bundled;
    const h = normalizeFavHost(urlOrHost);
    return h ? faviconCache.get(h) || '' : '';
  }

  async function primeFavicons(urlsOrHosts) {
    const hosts = [];
    const seen = new Set();
    for (const item of urlsOrHosts || []) {
      const h = normalizeFavHost(item);
      if (!h || seen.has(h)) continue;
      seen.add(h);
      const bundled = getBundledFavicon(h);
      if (bundled) {
        applyLiveFaviconToDom(h, bundled);
        continue;
      }
      hosts.push(h);
    }
    if (!hosts.length) return;
    try {
      const map = await Api.getCachedFavicons(hosts);
      if (map && typeof map === 'object') {
        for (const [h, dataUrl] of Object.entries(map)) {
          rememberFavicon(h, dataUrl);
          applyLiveFaviconToDom(h, dataUrl);
        }
      }
    } catch (_) {}
  }
  let geminiWidthPx = 480;
  let findBarOpen = false;
  let activeOverlay = null;
  let omniSuggestions = [];
  let omniSelectedIdx = -1;
  let omniDebounce = null;
  let lastRenderedInternalKey = '';
  let dragTabId = null;
  let knownTabIds = new Set();
  let hasRenderedTabsOnce = false;

  function activeTab() {
    return browserState.tabs.find((t) => t.id === browserState.activeTabId) || null;
  }

  function isInternalUrl(url) {
    return String(url || '').startsWith('luma://');
  }

  const keyedToastTimers = new Map();
  function toast(msg, key = '') {
    const stack = $('toastStack');
    if (key) {
      const existing = stack.querySelector(`.toast[data-toast-key="${CSS.escape(key)}"]`);
      if (existing) {
        existing.textContent = msg;
        clearTimeout(keyedToastTimers.get(key));
        keyedToastTimers.set(
          key,
          setTimeout(() => {
            existing.remove();
            keyedToastTimers.delete(key);
          }, 2200)
        );
        return;
      }
    }
    const el = document.createElement('div');
    el.className = 'toast';
    if (key) el.dataset.toastKey = key;
    el.textContent = msg;
    stack.appendChild(el);
    const tid = setTimeout(() => {
      el.remove();
      if (key) keyedToastTimers.delete(key);
    }, key ? 2200 : 2600);
    if (key) keyedToastTimers.set(key, tid);
  }

  let lastAppliedEffectiveTheme = '';
  let lastAppliedLayoutSig = '';
  let lastAppliedSettingsJson = '';

  function applySettings(next) {
    if (!next) return;
    settings = next;
    let sig = '';
    try {
      sig = JSON.stringify(next);
    } catch (_) {}
    if (sig && sig === lastAppliedSettingsJson) {
      return;
    }
    lastAppliedSettingsJson = sig;
    for (const field of [$('omniboxInput'), $('ntpSearchInput')]) {
      if (!field) continue;
      field.placeholder = Api.searchPrompt(next);
      field.setAttribute('aria-label', field.placeholder);
    }

    let effectiveTheme = next.theme || 'dark';
    if (effectiveTheme === 'system') {
      effectiveTheme = window.matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
    }
    if (effectiveTheme !== lastAppliedEffectiveTheme) {
      lastAppliedEffectiveTheme = effectiveTheme;
      document.documentElement.setAttribute('data-theme', effectiveTheme);
      applyLiveFaviconToDom('github.com', getBundledFavicon('github.com'));
    }

    const nextAccent = next.accentColor || '#4f8cff';
    if (document.documentElement.style.getPropertyValue('--accent') !== nextAccent) {
      document.documentElement.style.setProperty('--accent', nextAccent);
    }

    const appEl = $('app');
    appEl.classList.toggle('compact', !!next.compactMode);
    appEl.classList.toggle('layout-vertical', next.tabLayout === 'vertical');
    appEl.classList.toggle('layout-top', next.tabLayout !== 'vertical');

    const bmVisible = !!next.showBookmarksBar && bookmarks.some((b) => b.folder === 'Bookmarks Bar');
    $('verticalSidebar').classList.toggle('hidden', next.tabLayout !== 'vertical');
    $('bookmarksBar').classList.toggle('hidden', !bmVisible);
    $('homeBtn').classList.toggle('hidden', !next.showHomeButton);
    $('windowControls').classList.toggle('hidden-decor', !!next.useSystemTitlebar);

    if (Array.isArray(next?.ntpShortcuts) && next.ntpShortcuts.length) {
      const missing = next.ntpShortcuts.map((sc) => sc.url).filter((u) => {
        const h = normalizeFavHost(u);
        return h && !faviconCache.has(h);
      });
      if (missing.length) primeFavicons(missing);
    }

    const layoutSig = `${next.tabLayout}|${bmVisible ? 1 : 0}|${next.compactMode ? 1 : 0}|${next.useSystemTitlebar ? 1 : 0}`;
    if (layoutSig !== lastAppliedLayoutSig) {
      lastAppliedLayoutSig = layoutSig;
      scheduleSyncInsets();
    }
  }

  async function saveSettings(next) {
    const previous = settings;
    applySettings(next);
    try {
      const saved = await Api.updateSettings(next);
      if (settings === next) applySettings(saved);
      return saved;
    } catch (error) {
      if (settings === next) applySettings(previous);
      throw error;
    }
  }

  let insetRaf = null;
  function scheduleSyncInsets() {
    if (insetRaf) cancelAnimationFrame(insetRaf);
    insetRaf = requestAnimationFrame(() => {
      insetRaf = null;
      // Guard against minimized / 0x0 window states so restoring Luma never stutters or glitches
      if (document.visibilityState === 'hidden' || window.innerWidth < 100 || window.innerHeight < 100) {
        return;
      }
      const chromeTop = $('topChrome').getBoundingClientRect().height;
      let top = chromeTop;
      const left = !$('verticalSidebar').classList.contains('hidden')
        ? $('verticalSidebar').getBoundingClientRect().width
        : 0;

      // Gemini runs in its own zero-jump owned window (gemini-sheet); Rust reserves right inset only when Split-Docked
      const geminiW = 0;
      const right = 0;

      let overlayActive = false;
      if (activeOverlay === 'modal' || activeOverlay === 'tabctx') {
        overlayActive = true;
      }

      const geminiHeaderHeight = 0;

      const payload = {
        top: Math.ceil(top),
        left: Math.ceil(left),
        right: Math.ceil(right),
        bottom: 0,
        overlayActive,
        panelTop: Math.ceil(chromeTop),
        geminiOpen: geminiDrawerOpen,
        geminiWidth: Math.round(geminiW),
        geminiHeaderHeight: Math.ceil(geminiHeaderHeight),
      };
      const insetKey = JSON.stringify(payload);
      if (insetKey === lastSentInsetKey) return;
      lastSentInsetKey = insetKey;
      Api.setLayoutInsets(payload).catch(() => {});
    });
  }

  function closeAllOverlays() {
    omniFetchSeq++;
    clearTimeout(omniDebounce);
    activeOverlay = null;
    $('overlayBackdrop').classList.add('hidden');
    $('overlayBackdrop').classList.remove('modal-backdrop');
    $('omniboxDropdown').classList.add('hidden');
    if (Api.closeOmniboxPopup) Api.closeOmniboxPopup().catch(() => {});
    $('chromeMenu').classList.add('hidden');
    $('tabContextMenu').classList.add('hidden');
    $('modalDialog').classList.add('hidden');
    scheduleSyncInsets();
  }

  function openOverlay(kind) {
    closeAllOverlays();
    activeOverlay = kind;
    $('overlayBackdrop').classList.remove('hidden');
    $('overlayBackdrop').classList.toggle('modal-backdrop', kind === 'modal');
    scheduleSyncInsets();
  }

  function openModal({ title, bodyHtml, saveLabel = 'Save', cancelLabel = 'Cancel', danger = false, onSave }) {
    openOverlay('modal');
    const dlg = $('modalDialog');
    dlg.innerHTML = `
      <h3>${esc(title)}</h3>
      <div style="display:flex;flex-direction:column;gap:8px">${bodyHtml}</div>
      <div class="modal-error" role="alert" hidden></div>
      <div class="modal-actions">
        <button class="ghost-btn" id="mCancelBtn">${esc(cancelLabel)}</button>
        <button class="${danger ? 'ghost-btn danger' : 'primary-btn'}" id="mSaveBtn">${esc(saveLabel)}</button>
      </div>
    `;
    dlg.classList.remove('hidden');
    if (window.LumaPages && window.LumaPages.upgradeSelects) window.LumaPages.upgradeSelects(dlg);
    dlg.querySelector('#mCancelBtn').onclick = () => closeAllOverlays();
    const save = dlg.querySelector('#mSaveBtn');
    const error = dlg.querySelector('.modal-error');
    save.onclick = async () => {
      save.disabled = true;
      error.hidden = true;
      try {
        const message = await onSave(dlg);
        if (typeof message === 'string' && message) {
          error.textContent = message;
          error.hidden = false;
        } else if (activeOverlay === 'modal' && save.isConnected) {
          closeAllOverlays();
        }
      } catch {
        error.textContent = 'Could not save changes. Please try again.';
        error.hidden = false;
      } finally {
        save.disabled = false;
      }
    };
    const firstInput = dlg.querySelector('input, textarea');
    if (firstInput) firstInput.focus();
  }

  function openContextMenu(x, y, items) {
    openOverlay('tabctx');
    const menu = $('tabContextMenu');
    const approxH = items.length * 36 + 20;
    const maxLeft = Math.max(8, window.innerWidth - 250);
    const maxTop = Math.max(8, window.innerHeight - Math.min(approxH, 380));
    menu.style.left = `${Math.min(x, maxLeft)}px`;
    menu.style.top = `${Math.min(y, maxTop)}px`;
    menu.style.right = 'auto';

    menu.innerHTML = items
      .map((it, idx) => {
        if (it.sep) return `<div class="menu-sep"></div>`;
        return `<button class="menu-item ${it.danger ? 'danger' : ''}" data-cidx="${idx}">${esc(it.label)}</button>`;
      })
      .join('');
    menu.classList.remove('hidden');

    menu.querySelectorAll('[data-cidx]').forEach((btn) => {
      const idx = parseInt(btn.dataset.cidx, 10);
      btn.onclick = async () => {
        const handler = items[idx]?.onClick;
        closeAllOverlays();
        if (handler) await handler();
      };
    });
  }

  function pageCtx() {
    return {
      get settings() { return settings; },
      get browserState() { return browserState; },
      saveSettings,
      applySettings,
      toast,
      openModal,
      openContextMenu,
      createTab: (url, incognito = false) => Api.createTab(url, incognito, true, null),
      navigateActive: (input) => navigateActive(input),
      refreshBookmarksBar,
      toggleFlowDrawer,
      renderFlowCards,
      getCachedFavicon,
      normalizeFavHost,
      primeFavicons,
      getActiveDownloadMap: () => activeDownloadsById,
    };
  }

  function tabIconHtml(tab) {
    if (tab.isLoading) {
      return `<div class="tab-spinner"></div>`;
    }
    if (tab.isIncognito) {
      return `<div class="tab-favicon" title="Incognito">&#128374;</div>`;
    }
    const localFav = getCachedFavicon(tab.url);
    if (localFav) {
      return `<div class="tab-favicon"><img class="hide-on-err" src="${esc(localFav)}" alt="" /></div>`;
    }
    if (tab.favicon) {
      return `<div class="tab-favicon"><img class="hide-on-err" src="${esc(tab.favicon)}" alt="" /></div>`;
    }
    if (String(tab.url || '').startsWith('chrome-extension://')) {
      return `<div class="tab-favicon"><img src="assets/icons/ubol-on.png" alt="" /></div>`;
    }
    if (String(tab.url || '').startsWith('luma://flow')) {
      return `<div class="tab-favicon"><svg viewBox="0 0 24 24" width="15" height="15" fill="none"><rect x="0.5" y="0.5" width="23" height="23" rx="5.5" fill="#000000" stroke="rgba(255,255,255,0.22)" stroke-width="1"/><svg x="2" y="2" width="20" height="20" viewBox="0 -960 960 960" fill="#ffffff" shape-rendering="geometricPrecision"><path d="M220-477q0 63 23.5 109.5T307-287l30 21v-94q0-13 8.5-21.5T367-390q13 0 21.5 8.5T397-360v170q0 13-8.5 21.5T367-160H197q-13 0-21.5-8.5T167-190q0-13 8.5-21.5T197-220h100l-15-12q-64-51-93-111t-29-134q0-94 49.5-171.5T342-766q11-5 21 0t14 16q5 11 0 22.5T361-710q-64 34-102.5 96.5T220-477Zm520-6q0-48-23.5-97.5T655-668l-29-26v94q0 13-8.5 21.5T596-570q-13 0-21.5-8.5T566-600v-170q0-13 8.5-21.5T596-800h170q13 0 21.5 8.5T796-770q0 13-8.5 21.5T766-740H665l15 14q60 56 90 120t30 123q0 93-48 169.5T623-195q-11 6-22.5 1.5T584-210q-5-11 0-22.5t16-17.5q65-33 102.5-96T740-483Z"/></svg></svg></div>`;
    }
    return `<img class="tab-favicon" src="assets/luma.svg" alt="" />`;
  }

  function renderTabs() {
    const tabs = browserState.tabs || [];
    const groups = browserState.groups || [];
    const tabSig = JSON.stringify({
      active: browserState.activeTabId,
      groups,
      tabs: tabs.map((t) => [
        t.id, t.title, t.url, t.favicon, t.isLoading, t.isPinned, t.isMuted, t.isIncognito, t.isSleeping, t.groupId
      ]),
    });
    if (tabSig === lastTabsRenderKey) return;
    const prevActiveChanged = browserState.activeTabId !== lastActiveTabId;
    lastTabsRenderKey = tabSig;

    // Fast path: if tab IDs, order, pinned flags, and group layout didn't change, patch existing DOM nodes in-place!
    const structKey = JSON.stringify({
      groups: groups.map((g) => [g.id, g.name, g.color, g.collapsed]),
      tabs: tabs.map((t) => [t.id, t.isPinned, t.isIncognito, t.groupId, t.isSleeping, t.isMuted]),
      collapsedActive: groups.some((g) => g.collapsed) ? browserState.activeTabId : '',
    });

    if (hasRenderedTabsOnce && structKey === lastTabsStructKey) {
      const byId = new Map(tabs.map((t) => [t.id, t]));
      for (const container of [$('tabStrip'), $('verticalTabList')]) {
        container.querySelectorAll('.tab-item').forEach((el) => {
          const tab = byId.get(el.dataset.tabId);
          if (!tab) return;
          const isActive = tab.id === browserState.activeTabId;
          el.classList.toggle('active', isActive);
          el.setAttribute('aria-selected', String(isActive));
          const wantTitle = `${tab.title}\n${tab.url}`;
          if (el.title !== wantTitle) el.title = wantTitle;

          const titleEl = el.querySelector('.tab-title');
          const nextText = tab.title || 'New Tab';
          if (titleEl && titleEl.textContent !== nextText) {
            titleEl.textContent = nextText;
          }

          const iconSlot = el.querySelector('.tab-icon-slot');
          const iconSig = tab.isLoading ? 'loading' : `${tab.isIncognito ? 'inc' : ''}:${tab.favicon || tab.url}`;
          if (iconSlot && iconSlot.dataset.iconSig !== iconSig) {
            iconSlot.dataset.iconSig = iconSig;
            iconSlot.innerHTML = tabIconHtml(tab);
            const img = iconSlot.querySelector('img.hide-on-err');
            if (img) img.addEventListener('error', () => { img.style.display = 'none'; });
          }
        });
      }
      if (prevActiveChanged) {
        const activeTopEl = $('tabStrip').querySelector('.tab-item.active');
        if (activeTopEl) activeTopEl.scrollIntoView({ behavior: 'auto', block: 'nearest', inline: 'nearest' });
      }
      return;
    }

    lastTabsStructKey = structKey;
    const groupsById = new Map(groups.map((g) => [g.id, g]));
    const renderedGroupHeaders = new Set();

    const buildTabListHtml = () => {
      const chunks = [];
      for (const tab of tabs) {
        const grp = tab.groupId ? groupsById.get(tab.groupId) : null;
        if (grp && !renderedGroupHeaders.has(grp.id)) {
          renderedGroupHeaders.add(grp.id);
          chunks.push(
            `<div class="tab-group-pill grp-${esc(grp.color)}" data-group-id="${esc(grp.id)}" title="Click to collapse/expand • Right-click to edit">${esc(grp.name)}${grp.collapsed ? ' +' : ''}</div>`
          );
        }
        if (grp && grp.collapsed && tab.id !== browserState.activeTabId) {
          continue;
        }
        const isActive = tab.id === browserState.activeTabId;
        const isNewTab = hasRenderedTabsOnce && !knownTabIds.has(tab.id);
        const classes = [
          'tab-item',
          isActive ? 'active' : '',
          isNewTab ? 'tab-enter' : '',
          tab.isPinned ? 'pinned' : '',
          tab.isSleeping ? 'sleeping' : '',
          tab.isIncognito ? 'incognito' : '',
        ]
          .filter(Boolean)
          .join(' ');

        const iconSig = tab.isLoading ? 'loading' : `${tab.isIncognito ? 'inc' : ''}:${tab.favicon || tab.url}`;
        chunks.push(`
          <div class="${classes}" data-tab-id="${esc(tab.id)}" draggable="true" role="tab" aria-selected="${isActive}" title="${esc(tab.title)}&#10;${esc(tab.url)}">
            ${grp ? `<span class="tab-group-bar grp-${esc(grp.color)}"></span>` : ''}
            <span class="tab-icon-slot" data-icon-sig="${esc(iconSig)}">${tabIconHtml(tab)}</span>
            <span class="tab-title">${esc(tab.title || 'New Tab')}</span>
            ${tab.isSleeping ? `<span class="tab-badge" title="Sleeping tab (0 RAM)">Zzz</span>` : ''}
            ${tab.isMuted ? `<span class="tab-badge" title="Muted">M</span>` : ''}
            <button class="tab-close" data-close-tab="${esc(tab.id)}" title="Close Tab">&times;</button>
          </div>
        `);
      }
      return chunks.join('');
    };

    const htmlTop = buildTabListHtml();
    renderedGroupHeaders.clear();
    const htmlVert = buildTabListHtml();

    $('tabStrip').innerHTML = htmlTop;
    $('verticalTabList').innerHTML = htmlVert;

    const bindTabContainer = (container) => {
      container.querySelectorAll('.tab-item').forEach((el) => {
        const tid = el.dataset.tabId;
        el.addEventListener('mousedown', (e) => {
          if (e.button !== 0 || e.target.closest('.tab-close')) return;
          if (browserState.activeTabId !== tid) Api.activateTab(tid);
        });
        el.addEventListener('auxclick', (e) => {
          if (e.button === 1) {
            e.preventDefault();
            animateCloseTab(tid);
          }
        });
        el.addEventListener('contextmenu', (e) => {
          e.preventDefault();
          openTabContextMenu(tid, e.clientX, e.clientY);
        });
        el.addEventListener('dragstart', () => {
          dragTabId = tid;
        });
        el.addEventListener('dragover', (e) => {
          e.preventDefault();
          el.classList.add('drag-over');
        });
        el.addEventListener('dragleave', () => el.classList.remove('drag-over'));
        el.addEventListener('drop', (e) => {
          e.preventDefault();
          el.classList.remove('drag-over');
          if (dragTabId && dragTabId !== tid) {
            const idx = browserState.tabs.findIndex((t) => t.id === tid);
            if (idx >= 0) Api.reorderTab(dragTabId, idx);
          }
          dragTabId = null;
        });
      });

      container.querySelectorAll('img.hide-on-err').forEach((img) => {
        img.addEventListener('error', () => { img.style.display = 'none'; });
      });

      container.querySelectorAll('.tab-close').forEach((btn) => {
        btn.addEventListener('click', (e) => {
          e.stopPropagation();
          animateCloseTab(btn.dataset.closeTab);
        });
      });

      container.querySelectorAll('.tab-group-pill').forEach((pill) => {
        const gid = pill.dataset.groupId;
        pill.addEventListener('click', () => {
          const grp = browserState.groups.find((g) => g.id === gid);
          if (grp) Api.updateTabGroup(gid, { collapsed: !grp.collapsed });
        });
        pill.addEventListener('contextmenu', (e) => {
          e.preventDefault();
          const grp = browserState.groups.find((g) => g.id === gid);
          if (!grp) return;
          openModal({
            title: 'Edit Tab Group',
            bodyHtml: `
              <input id="mGrpName" class="text-input" value="${esc(grp.name)}" placeholder="Group name" />
              <select id="mGrpColor" class="select-input">
                ${['blue', 'cyan', 'green', 'yellow', 'orange', 'red', 'pink', 'purple']
                  .map((c) => `<option value="${c}" ${grp.color === c ? 'selected' : ''}>${c}</option>`)
                  .join('')}
              </select>
              <button type="button" id="mGrpUngroup" class="ghost-btn danger">Ungroup / Delete Group</button>
            `,
            onSave: async (dlg) => {
              await Api.updateTabGroup(gid, {
                name: dlg.querySelector('#mGrpName').value.trim() || 'Group',
                color: dlg.querySelector('#mGrpColor').value,
              });
            },
          });
          const unBtn = $('modalDialog').querySelector('#mGrpUngroup');
          if (unBtn) {
            unBtn.onclick = async () => {
              await Api.deleteTabGroup(gid);
              closeAllOverlays();
            };
          }
        });
      });
    };

    bindTabContainer($('tabStrip'));
    bindTabContainer($('verticalTabList'));

    if (prevActiveChanged) {
      const activeTopEl = $('tabStrip').querySelector('.tab-item.active');
      if (activeTopEl) activeTopEl.scrollIntoView({ behavior: 'auto', block: 'nearest', inline: 'nearest' });
    }

    knownTabIds = new Set(tabs.map((t) => t.id));
    hasRenderedTabsOnce = true;
  }

  function animateCloseTab(tid) {
    const els = document.querySelectorAll(`.tab-item[data-tab-id="${CSS.escape(tid)}"]`);
    if (els.length) {
      els.forEach((el) => el.classList.add('tab-closing'));
      setTimeout(() => Api.closeTab(tid), 70);
    } else {
      Api.closeTab(tid);
    }
  }

  function extensionPinIconHtml(sc) {
    const lower = String(sc.name || '').toLowerCase();
    const isUbol = sc.id === 'ext-adblock-ddkjiahe' || lower.includes('ublock origin lite');
    const isUbo = !isUbol && (sc.id.startsWith('ext-adblock-') || lower.includes('ublock') || lower.includes('adblock'));

    if (isUbol) {
      const src = sc.enabled ? 'assets/icons/ubol-on.png' : 'assets/icons/ubol-off.png';
      return `<img class="ext-pin-img" src="${src}" alt="" />`;
    }
    if (isUbo) {
      const src = sc.enabled ? 'assets/icons/ubo-on.png' : 'assets/icons/ubo-off.png';
      return `<img class="ext-pin-img" src="${src}" alt="" />`;
    }
    if (sc.id === 'builtin-dark-reader' || lower.includes('dark reader')) {
      return `<img class="ext-pin-img ${sc.enabled ? '' : 'dimmed'}" src="assets/icons/darkreader.png" alt="" />`;
    }
    if (sc.icon && (sc.icon.startsWith('data:image/') || sc.icon.startsWith('assets/'))) {
      return `<img class="ext-pin-img ${sc.enabled ? '' : 'dimmed'}" src="${esc(sc.icon)}" alt="" />`;
    }
    const ch = esc((sc.name || 'E').trim().slice(0, 1).toUpperCase());
    return `<span class="ext-pin-letter ${sc.enabled ? '' : 'dimmed'}">${ch}</span>`;
  }

  function formatExtBadge(n) {
    if (n >= 1000) return `${(n / 1000).toFixed(1).replace(/\.0$/, '')}k`;
    return String(n);
  }

  function updateExtensionBadges() {
    const tab = activeTab();
    const count = (tab && !isInternalUrl(tab.url) && tab.extBlockedCount) || 0;
    document.querySelectorAll('.ext-pin-btn[data-is-adblock="1"]').forEach((btn) => {
      const badge = btn.querySelector('.ext-pin-badge');
      if (!badge) return;
      const isEnabled = btn.dataset.extEnabled === '1';
      badge.textContent = formatExtBadge(count);
      badge.classList.toggle('hidden', count === 0 || !isEnabled);
    });
  }

  async function refreshExtensionsToolbar() {
    const bar = $('extensionsToolbar');
    if (!bar) return;
    installedExtensions = await Api.getUserscripts().catch(() => []);
    // Show user-installed extensions (including uBlock Origin / uBlock Lite) + Dark Reader when enabled
    const pinned = installedExtensions
      .filter((sc) => !sc.builtIn || (sc.id === 'builtin-dark-reader' && sc.enabled))
      .slice(0, 6);

    bar.innerHTML = pinned
      .map((sc) => {
        const lower = String(sc.name || '').toLowerCase();
        const isAdblock = sc.id.startsWith('ext-adblock-') || lower.includes('ublock') || lower.includes('adblock');
        return `<button class="ext-pin-btn" data-ext-id="${esc(sc.id)}" data-is-adblock="${isAdblock ? '1' : '0'}" data-ext-enabled="${sc.enabled ? '1' : '0'}" title="${esc(sc.name)} (${sc.enabled ? 'Active' : 'Paused'})">
          ${extensionPinIconHtml(sc)}
          ${isAdblock ? `<span class="ext-pin-badge hidden" data-adblock-badge="1">0</span>` : ''}
        </button>`;
      })
      .join('');

    bar.querySelectorAll('.ext-pin-btn').forEach((btn) => {
      btn.addEventListener('mousedown', (e) => {
        if (e.button !== 0) return;
        e.preventDefault();
        closeAllOverlays();
        const r = btn.getBoundingClientRect();
        if (btn.dataset.isAdblock === '1') {
          Api.openUblockPopup(btn.dataset.extId, Math.round(r.right), Math.round(r.bottom)).catch(() => {
            Api.showSingleExtensionMenu(btn.dataset.extId, Math.round(r.right), Math.round(r.bottom + 6)).catch(() => {});
          });
        } else {
          Api.showSingleExtensionMenu(btn.dataset.extId, Math.round(r.right), Math.round(r.bottom + 6)).catch(() => {});
        }
      });
    });

    updateExtensionBadges();
  }

  function findMatchingBookmark(url) {
    if (!url) return null;
    const norm = (u) => String(u || '').trim().replace(/\/+$/, '').toLowerCase();
    const target = norm(url);
    let hit = bookmarks.find((b) => norm(b.url) === target);
    if (hit) return hit;
    const curHost = hostOf(url);
    if (curHost) {
      // Also match root homepage bookmarks (e.g. https://en.wikipedia.org when redirected to /wiki/Main_Page)
      hit = bookmarks.find((b) => {
        try {
          const parsed = new URL(b.url);
          const p = parsed.pathname.replace(/\/+$/, '');
          return parsed.hostname.toLowerCase() === curHost.toLowerCase() && (p === '' || p === '/wiki/main_page');
        } catch (_) {
          return false;
        }
      });
    }
    return hit || null;
  }

  function updateToolbarForActiveTab() {
    const tab = activeTab();
    const stage = $('pageStage');
    const secBtn = $('siteSecurityBtn');
    const secIcon = $('securityIcon');

    const iconSearch = `<span class="ui-ico ui-ico-sm ico-search" aria-hidden="true"></span>`;
    const iconLock = `<span class="ui-ico ui-ico-sm ico-tune" aria-hidden="true"></span>`;
    const iconWarn = `<span class="ui-ico ui-ico-sm ico-warning" aria-hidden="true"></span>`;

    // Zero-tab mode: show main Luma Home screen directly without requiring a "New Tab" tab!
    if (!tab) {
      $('backBtn').disabled = true;
      $('forwardBtn').disabled = true;
      if (
        document.activeElement !== $('omniboxInput') &&
        !(preservedSearchFocus && preservedSearchFocus.id === 'omniboxInput')
      ) {
        $('omniboxInput').value = '';
      }
      secBtn.classList.remove('secure', 'insecure', 'internal');
      secBtn.classList.add('internal');
      secIcon.innerHTML = iconSearch;
      $('reloadBtn').classList.remove('is-loading');
      $('reloadBtn').title = 'Reload (Ctrl+R)';
      $('zoomBadge').classList.add('hidden');
      $('bookmarkStarBtn').classList.remove('starred');
      const extBtn = $('installExtBtn');
      if (extBtn) extBtn.classList.add('hidden');

      const switchedToEmpty = lastActiveTabId !== null;
      lastActiveTabId = null;

      stage.classList.remove('external-active');
      stage.classList.add('ntp-active');
      if (lastRenderedInternalKey !== 'empty::luma://newtab') {
        lastRenderedInternalKey = 'empty::luma://newtab';
        window.LumaPages.renderInternalPage(stage, 'luma://newtab', pageCtx());
      }
      if (switchedToEmpty) {
        focusAddressBarForNewTab();
      }
      return;
    }

    $('backBtn').disabled = !tab.canGoBack;
    $('forwardBtn').disabled = !tab.canGoForward;

    if (
      document.activeElement !== $('omniboxInput') &&
      !(preservedSearchFocus && preservedSearchFocus.id === 'omniboxInput')
    ) {
      $('omniboxInput').value = tab.url === 'luma://newtab' ? '' : tab.url;
    }

    secBtn.classList.remove('secure', 'insecure', 'internal');
    if (isInternalUrl(tab.url)) {
      secBtn.classList.add('internal');
      secIcon.innerHTML = iconSearch;
    } else if (tab.url.startsWith('https://')) {
      secBtn.classList.add('secure');
      secIcon.innerHTML = iconLock;
    } else {
      secBtn.classList.add('insecure');
      secIcon.innerHTML = iconWarn;
    }

    $('reloadBtn').classList.toggle('is-loading', !!tab.isLoading);
    $('reloadBtn').title = tab.isLoading ? 'Stop Loading' : 'Reload (Ctrl+R)';

    const pct = Math.round((tab.zoom || 1) * 100);
    $('zoomBadge').textContent = `${pct}%`;
    $('zoomBadge').classList.toggle('hidden', pct === 100 || isInternalUrl(tab.url));

    const matchedBm = findMatchingBookmark(tab.url);
    $('bookmarkStarBtn').classList.toggle('starred', !!matchedBm);

    updateExtensionBadges();

    const isCwsDetail =
      /^https?:\/\/(chromewebstore\.google\.com|chrome\.google\.com\/webstore)\/detail\//i.test(tab.url || '');
    const extBtn = $('installExtBtn');
    if (extBtn) extBtn.classList.toggle('hidden', !isCwsDetail);

    // If a webpage starts navigating while the omnibox dropdown was still open, dismiss it immediately
    if (tab.isLoading && activeOverlay === 'omnibox' && document.activeElement !== $('omniboxInput')) {
      closeAllOverlays();
    }

    const switchedTab = lastActiveTabId !== tab.id;
    lastActiveTabId = tab.id;

    if (isInternalUrl(tab.url)) {
      stage.classList.remove('external-active');
      stage.classList.toggle('ntp-active', tab.url === 'luma://newtab');
      const key = `${tab.id}::${tab.url}`;
      if (lastRenderedInternalKey !== key) {
        lastRenderedInternalKey = key;
        window.LumaPages.renderInternalPage(stage, tab.url, pageCtx());
      }
      if (tab.url.startsWith('luma://downloads')) {
        clearDownloadDoneIndicator();
      }
      if (switchedTab && tab.url === 'luma://newtab') {
        focusAddressBarForNewTab();
      }
    } else {
      if (lastRenderedInternalKey || stage.firstElementChild) window.LumaPages.disposeInternalPage();
      lastRenderedInternalKey = '';
      stage.classList.remove('ntp-active');
      stage.classList.add('external-active');
      stage.innerHTML = '';
    }
  }

  function focusAddressBarForNewTab() {
    const omni = $('omniboxInput');
    if (!omni) return;
    suppressNextOmniFocusDropdown = true;
    const ensureFocused = (selectAll) => {
      const cur = activeTab();
      if (cur && cur.url !== 'luma://newtab') return;
      if (userInteractedOutsideOmni && Date.now() - appBootAt < 3000) return;
      if (!windowHasOsFocus) return;
      if (document.activeElement !== omni) {
        suppressNextOmniFocusDropdown = true;
        omni.focus({ preventScroll: true });
        if (selectAll && !omni.value) {
          omni.select();
        }
      } else if (selectAll && !omni.value) {
        omni.select();
      }
    };
    Api.focusChromeUi()
      .catch(() => {})
      .finally(() => {
        requestAnimationFrame(() => ensureFocused(true));
      });
    requestAnimationFrame(() => ensureFocused(true));
    setTimeout(() => ensureFocused(false), 80);
    if (Date.now() - appBootAt < 2500) {
      setTimeout(() => ensureFocused(false), 260);
      setTimeout(() => ensureFocused(false), 750);
    }
  }

  function applyBrowserState(snap) {
    browserState = snap;
    renderTabs();
    updateToolbarForActiveTab();
    updatePasswordKeyButton();
    scheduleSyncInsets();
  }

  async function navigateActive(input) {
    closeAllOverlays();
    clearPreservedSearchFocus();
    $('omniboxInput').blur();
    const tab = activeTab();
    if (!tab) {
      await Api.createTab(input, false, true, null);
      return;
    }
    await Api.navigateTab(tab.id, input);
  }

  async function refreshBookmarksBar() {
    bookmarks = await Api.getBookmarks().catch(() => []);
    const barItems = bookmarks.filter((b) => b.folder === 'Bookmarks Bar');
    const bar = $('bookmarksBar');
    const shouldShow = !!settings?.showBookmarksBar && barItems.length > 0;
    bar.classList.toggle('hidden', !shouldShow);

    bar.innerHTML = barItems
      .map((b) => {
        const h = normalizeFavHost(b.url);
        const cachedData = h ? getCachedFavicon(h) : '';
        const favSrc =
          cachedData ||
          b.favicon ||
          (h && !isInternalUrl(b.url)
            ? 'https:' + '//www.google.com/s2/favicons?domain=' + encodeURIComponent(h) + '&sz=64'
            : '');
        return `
      <button class="bm-chip" data-bm-id="${esc(b.id)}" data-url="${esc(b.url)}" title="${esc(b.title)}&#10;${esc(b.url)}">
        ${favSrc ? `<img class="hide-on-err" ${h ? `data-fav-host="${esc(h)}"` : ''} decoding="sync" src="${esc(favSrc)}" alt="" />` : ''}
        <span>${esc(b.title)}</span>
      </button>`;
      })
      .join('');

    bar.querySelectorAll('img.hide-on-err').forEach((img) => {
      img.addEventListener('error', () => { img.style.display = 'none'; });
    });

    bar.querySelectorAll('.bm-chip').forEach((btn) => {
      const bmId = btn.dataset.bmId;
      const bm = barItems.find((x) => x.id === bmId);
      btn.addEventListener('click', () => navigateActive(btn.dataset.url));
      btn.addEventListener('auxclick', (e) => {
        if (e.button === 1) Api.createTab(btn.dataset.url, false, false, null);
      });
      btn.addEventListener('contextmenu', (e) => {
        e.preventDefault();
        e.stopPropagation();
        if (!bm) return;
        openContextMenu(e.clientX, e.clientY, [
          { label: 'Open in New Tab', onClick: () => Api.createTab(bm.url, false, true, null) },
          { label: 'Open in Incognito Tab', onClick: () => Api.createTab(bm.url, true, true, null) },
          { sep: true },
          {
            label: 'Edit Bookmark...',
            onClick: () => {
              openModal({
                title: 'Edit Bookmark',
                bodyHtml: `
                  <input id="mBmT" class="text-input" value="${esc(bm.title)}" placeholder="Title" />
                  <input id="mBmU" class="text-input" value="${esc(bm.url)}" placeholder="URL" />
                `,
                onSave: async (dlg) => {
                  const title = dlg.querySelector('#mBmT').value.trim();
                  const url = dlg.querySelector('#mBmU').value.trim();
                  if (!url) return 'Enter a bookmark URL.';
                  await Api.updateBookmark(bm.id, title || url, url, bm.folder || 'Bookmarks Bar');
                  await refreshBookmarksBar();
                  toast('Bookmark updated');
                },
              });
            },
          },
          {
            label: 'Remove from Bookmarks Bar',
            danger: true,
            onClick: async () => {
              await Api.deleteBookmark(bm.id);
              await refreshBookmarksBar();
              toast('Bookmark removed');
            },
          },
          { sep: true },
          {
            label: 'Clear Entire Bookmarks Bar',
            danger: true,
            onClick: async () => {
              const n = await Api.clearBookmarksFolder('Bookmarks Bar');
              await refreshBookmarksBar();
              toast(`Cleared ${n} bookmark(s) from bar`);
            },
          },
          {
            label: 'Hide Bookmarks Bar',
            onClick: async () => {
              await saveSettings({ ...settings, showBookmarksBar: false });
              toast('Bookmarks bar hidden');
            },
          },
        ]);
      });
    });

    bar.oncontextmenu = (e) => {
      if (e.target.closest('.bm-chip')) return;
      e.preventDefault();
      openContextMenu(e.clientX, e.clientY, [
        {
          label: 'Clear Entire Bookmarks Bar',
          danger: true,
          onClick: async () => {
            const n = await Api.clearBookmarksFolder('Bookmarks Bar');
            await refreshBookmarksBar();
            toast(`Cleared ${n} bookmark(s) from bar`);
          },
        },
        {
          label: 'Hide Bookmarks Bar',
          onClick: async () => {
            await saveSettings({ ...settings, showBookmarksBar: false });
            toast('Bookmarks bar hidden');
          },
        },
      ]);
    };

    scheduleSyncInsets();
    updateToolbarForActiveTab();
  }

  function omniIconHtml(s) {
    const kind = s.kind || 'search';
    const urlStr = String(s.url || '');
    const h = hostOf(urlStr);

    const svgClock = `<svg viewBox="0 -960 960 960" width="16" height="16" fill="currentColor"><path d="M477-120q-142 0-243.5-95.5T121-451q-1-12 7.5-21t21.5-9q12 0 20.5 8.5T181-451q11 115 95 193t201 78q127 0 215-89t88-216q0-124-89-209.5T477-780q-68 0-127.5 31T246-667h75q13 0 21.5 8.5T351-637q0 13-8.5 21.5T321-607H172q-13 0-21.5-8.5T142-637v-148q0-13 8.5-21.5T172-815q13 0 21.5 8.5T202-785v76q52-61 123.5-96T477-840q75 0 141 28t115.5 76.5Q783-687 811.5-622T840-482q0 75-28.5 141t-78 115Q684-177 618-148.5T477-120Zm34-374 115 113q9 9 9 21.5t-9 21.5q-9 9-21 9t-21-9L460-460q-5-5-7-10.5t-2-11.5v-171q0-13 8.5-21.5T481-683q13 0 21.5 8.5T511-653v159Z"/></svg>`;
    const svgSearch = `<svg viewBox="0 -960 960 960" width="16" height="16" fill="currentColor"><path d="M378-329q-108.16 0-183.08-75Q120-479 120-585t75-181q75-75 181.5-75t181 75Q632-691 632-584.85 632-542 618-502q-14 40-42 75l242 240q9 8.56 9 21.78T818-143q-9 9-22.22 9-13.22 0-21.78-9L533-384q-30 26-69.96 40.5Q423.08-329 378-329Zm-1-60q81.25 0 138.13-57.5Q572-504 572-585t-56.87-138.5Q458.25-781 377-781q-82.08 0-139.54 57.5Q180-666 180-585t57.46 138.5Q294.92-389 377-389Z"/></svg>`;
    const svgStar = `<svg viewBox="0 -960 960 960" width="16" height="16" fill="currentColor" style="color:#f5b942"><path d="M480-269 294-157q-8 5-17 4.5t-16-5.5q-7-5-10.5-13t-1.5-18l49-212-164-143q-8-7-9.5-15.5t.5-16.5q2-8 9-13.5t17-6.5l217-19 84-200q4-9 12-13.5t16-4.5q8 0 16 4.5t12 13.5l84 200 217 19q10 1 17 6.5t9 13.5q2 8 .5 16.5T826-544L662-401l49 212q2 10-1.5 18T699-158q-7 5-16 5.5t-17-4.5L480-269Z"/></svg>`;
    const svgTab = `<svg viewBox="0 -960 960 960" width="16" height="16" fill="currentColor"><path d="M140-220h680v-347H554q-12.75 0-21.37-8.63Q524-584.25 524-597v-143H140v520Zm0 60q-24 0-42-18t-18-42v-520q0-24 18-42t42-18h680q24 0 42 18t18 42v520q0 24-18 42t-42 18H140Zm0-60v-520 520Z"/></svg>`;
    const svgGlobe = `<svg viewBox="0 -960 960 960" width="16" height="16" fill="currentColor"><path d="M324-111.5Q251-143 197-197t-85.5-127Q80-397 80-480t31.5-156Q143-709 197-763t127-85.5Q397-880 480-880t156 31.5Q709-817 763-763t85.5 127Q880-563 880-480t-31.5 156Q817-251 763-197t-127 85.5Q563-80 480-80t-156-31.5ZM437-141v-82q-35 0-59-26t-24-61v-44L149-559q-5 20-7 39.5t-2 39.5q0 130 84.5 227T437-141Zm294-108q44-48 66.5-107.5T820-480q0-106-58-192.5T607-799v18q0 35-24 61t-59 26h-87v87q0 17-13.5 28T393-568h-83v88h258q17 0 28 13t11 30v127h43q29 0 51 17t30 44Z"/></svg>`;

    if (kind === 'search') {
      return `<span class="omni-row-icon" title="Search">${svgSearch}</span>`;
    }
    if (kind === 'bang') {
      return `<span class="omni-row-icon" title="Shortcut" style="color:var(--accent)"><svg viewBox="0 -960 960 960" width="16" height="16" fill="currentColor"><path d="m393-165 279-335H492l36-286-253 366h154l-36 255Zm-33-195H217q-18 0-26.5-16t2.5-31l338-488q8-11 20-15t24 1q12 5 19 16t5 24l-39 309h176q19 0 27 17t-4 32L388-66q-8 10-20.5 13T344-55q-11-5-17.5-16T322-95l38-265Zm113-115Z"/></svg></span>`;
    }
    if (kind === 'internal') {
      return `<span class="omni-row-icon"><img src="assets/luma.svg" width="16" height="16" alt="" /></span>`;
    }

    // For website rows (history, bookmark, open tab, direct URL), show the actual website favicon just like Chrome!
    if (h && !isInternalUrl(urlStr)) {
      const cached = getCachedFavicon(h);
      const fallbackSvg = kind === 'bookmark' ? svgStar : kind === 'tab' ? svgTab : kind === 'history' ? svgClock : svgGlobe;
      if (cached) {
        return `<span class="omni-row-icon has-fav"><img class="omni-fav-img" src="${esc(cached)}" alt="" /><span class="omni-fav-fb" style="display:none">${fallbackSvg}</span></span>`;
      }
      return `<span class="omni-row-icon">${fallbackSvg}</span>`;
    }

    if (kind === 'history') return `<span class="omni-row-icon">${svgClock}</span>`;
    if (kind === 'bookmark') return `<span class="omni-row-icon">${svgStar}</span>`;
    if (kind === 'tab') return `<span class="omni-row-icon">${svgTab}</span>`;
    return `<span class="omni-row-icon">${svgGlobe}</span>`;
  }

  function renderOmniboxDropdown() {
    const dd = $('omniboxDropdown');
    if (!omniSuggestions.length) {
      dd.classList.add('hidden');
      if (Api.closeOmniboxPopup) Api.closeOmniboxPopup().catch(() => {});
      if (activeOverlay === 'omnibox') closeAllOverlays();
      return;
    }
    const tab = activeTab();
    const isExternalActive = !!(tab && !isInternalUrl(tab.url));
    const rect = $('omniboxWrap').getBoundingClientRect();

    if (isExternalActive && Api.showOmniboxPopup) {
      activeOverlay = 'omnibox';
      dd.classList.add('hidden');
      const itemsWithFav = omniSuggestions.map((item) => {
        const h = normalizeFavHost(item.url);
        return {
          ...item,
          favicon: h ? getCachedFavicon(h) : '',
        };
      });
      Api.showOmniboxPopup(
        Math.round(rect.left),
        Math.round(rect.bottom + 6),
        Math.round(Math.max(rect.width, 340)),
        itemsWithFav,
        omniSelectedIdx
      ).catch(() => {});
      return;
    }

    if (activeOverlay !== 'omnibox') openOverlay('omnibox');
    dd.style.top = `${Math.round(rect.bottom + 6)}px`;
    dd.style.left = `${Math.round(rect.left)}px`;
    dd.style.width = `${Math.round(Math.max(rect.width, 320))}px`;
    dd.style.maxHeight = `${Math.max(180, Math.min(460, Math.floor(window.innerHeight * 0.55)))}px`;
    dd.style.transform = 'none';
    dd.innerHTML = omniSuggestions
      .map(
        (s, i) => `
      <div class="omni-row ${i === omniSelectedIdx ? 'selected' : ''}" data-idx="${i}">
        ${omniIconHtml(s)}
        <div class="omni-row-text">
          <div class="omni-row-title">${esc(s.title)}</div>
          <div class="omni-row-sub">${esc(s.subtitle)}</div>
        </div>
        ${s.kind === 'tab' ? '<span class="omni-row-badge">Switch to tab</span>' : ''}
      </div>`
      )
      .join('');
    dd.classList.remove('hidden');

    dd.querySelectorAll('img.omni-fav-img').forEach((img) => {
      img.addEventListener('error', () => {
        img.style.display = 'none';
        if (img.parentElement) img.parentElement.classList.remove('has-fav');
        if (img.nextElementSibling) img.nextElementSibling.style.display = 'flex';
      });
    });

    dd.querySelectorAll('.omni-row').forEach((row) => {
      row.addEventListener('mousedown', (e) => {
        e.preventDefault();
        pickOmniboxSuggestion(parseInt(row.dataset.idx, 10));
      });
    });
  }

  function pickOmniboxSuggestion(idx) {
    const item = omniSuggestions[idx];
    if (!item) return;
    closeAllOverlays();
    if (item.tabId) {
      Api.activateTab(item.tabId);
    } else {
      navigateActive(item.url);
    }
  }

  function openChromeMenu() {
    if (activeOverlay === 'menu') {
      closeAllOverlays();
      return;
    }
    openOverlay('menu');
    const tab = activeTab();
    const zoomPct = Math.round(((tab && tab.zoom) || 1) * 100);
    const menu = $('chromeMenu');
    const navRect = $('navBar').getBoundingClientRect();
    menu.style.top = `${Math.round(navRect.bottom + 4)}px`;
    menu.style.right = '10px';
    menu.style.left = 'auto';
    menu.innerHTML = `
      <button class="menu-item" data-act="newtab"><span>New Tab</span><span class="menu-kbd">Ctrl+T</span></button>
      <button class="menu-item" data-act="incognito"><span>New Incognito Tab</span><span class="menu-kbd">Ctrl+Shift+N</span></button>
      <button class="menu-item" data-act="reopen"><span>Reopen Closed Tab (${browserState.closedTabsCount})</span><span class="menu-kbd">Ctrl+Shift+T</span></button>
      <div class="menu-sep"></div>
      <div class="menu-zoom-row">
        <span>Zoom</span>
        <div class="menu-zoom-btns">
          <button class="ghost-btn small" data-act="zoomOut">&minus;</button>
          <button class="ghost-btn small" data-act="zoomReset">${zoomPct}%</button>
          <button class="ghost-btn small" data-act="zoomIn">+</button>
        </div>
      </div>
      <div class="menu-sep"></div>
      <button class="menu-item" data-act="gemini"><span>Gemini AI Side Panel</span><span class="menu-kbd">Ctrl+Shift+G</span></button>
      <button class="menu-item" data-act="flow"><span>Luma Flow Sync</span><span class="menu-kbd">Ctrl+Shift+F</span></button>
      <button class="menu-item" data-act="history"><span>History</span><span class="menu-kbd">Ctrl+H</span></button>
      <button class="menu-item" data-act="bookmarks"><span>Bookmarks Manager</span><span class="menu-kbd">Ctrl+Shift+O</span></button>
      <button class="menu-item" data-act="downloads"><span>Downloads</span><span class="menu-kbd">Ctrl+J</span></button>
      <button class="menu-item" data-act="passwords"><span>Passwords & Logins</span><span class="menu-kbd"></span></button>
      <button class="menu-item" data-act="extensions"><span>Extensions & Userscripts</span><span class="menu-kbd"></span></button>
      <div class="menu-sep"></div>
      <button class="menu-item" data-act="find"><span>Find in Page...</span><span class="menu-kbd">Ctrl+F</span></button>
      <button class="menu-item" data-act="print"><span>Print...</span><span class="menu-kbd">Ctrl+P</span></button>
      <button class="menu-item" data-act="devtools"><span>Developer Tools</span><span class="menu-kbd">F12</span></button>
      <button class="menu-item" data-act="sleepAll"><span>Sleep Idle Tabs (Free RAM)</span><span class="menu-kbd"></span></button>
      <button class="menu-item" data-act="fullscreen"><span>Toggle Fullscreen</span><span class="menu-kbd">F11</span></button>
      <div class="menu-sep"></div>
      <button class="menu-item" data-act="settings"><span>Settings</span><span class="menu-kbd">Ctrl+,</span></button>
    `;
    menu.classList.remove('hidden');
    scheduleSyncInsets();

    menu.querySelectorAll('[data-act]').forEach((btn) => {
      btn.onclick = async () => {
        const act = btn.dataset.act;
        const cur = activeTab();
        closeAllOverlays();
        if (act === 'newtab') Api.createTab('luma://newtab', false, true, null);
        else if (act === 'incognito') Api.createTab('luma://newtab', true, true, null);
        else if (act === 'reopen') Api.reopenClosedTab();
        else if (act === 'gemini') toggleGeminiDrawer();
        else if (act === 'flow') toggleFlowDrawer();
        else if (act === 'history') Api.createTab('luma://history', false, true, null);
        else if (act === 'bookmarks') Api.createTab('luma://bookmarks', false, true, null);
        else if (act === 'downloads') Api.createTab('luma://downloads', false, true, null);
        else if (act === 'passwords') Api.createTab('luma://passwords', false, true, null);
        else if (act === 'extensions') Api.createTab('luma://extensions', false, true, null);
        else if (act === 'settings') Api.createTab('luma://settings', false, true, null);
        else if (act === 'find') toggleFindBar(true);
        else if (act === 'print' && cur) Api.printTab(cur.id);
        else if (act === 'devtools') Api.toggleDevtools(cur && !isInternalUrl(cur.url) ? cur.id : null);
        else if (act === 'sleepAll') {
          const n = await Api.sleepAllBackgroundTabs();
          toast(`Slept ${n} background tab(s)`);
        } else if (act === 'fullscreen') Api.windowToggleFullscreen();
        else if (act === 'zoomIn' && cur) Api.setTabZoom(cur.id, (cur.zoom || 1) + 0.1);
        else if (act === 'zoomOut' && cur) Api.setTabZoom(cur.id, (cur.zoom || 1) - 0.1);
        else if (act === 'zoomReset' && cur) Api.setTabZoom(cur.id, 1.0);
      };
    });
  }


  function openNewTabGroupModal(tabId) {
    openModal({
      title: 'Create Tab Group',
      bodyHtml: `
        <input id="mNgName" class="text-input" placeholder="Group name (e.g. Work, Gaming)" />
        <select id="mNgColor" class="select-input">
          <option value="blue">Blue</option>
          <option value="cyan">Cyan</option>
          <option value="green">Green</option>
          <option value="purple">Purple</option>
          <option value="orange">Orange</option>
          <option value="pink">Pink</option>
          <option value="yellow">Yellow</option>
          <option value="red">Red</option>
        </select>
      `,
      onSave: async (dlg) => {
        await Api.createTabGroup(
          dlg.querySelector('#mNgName').value.trim() || 'Group',
          dlg.querySelector('#mNgColor').value,
          tabId
        );
      },
    });
  }

  function openTabContextMenu(tabId, x, y) {
    const tab = browserState.tabs.find((t) => t.id === tabId);
    if (!tab) return;
    closeAllOverlays();
    if (Api.showTabContextMenu) {
      Api.showTabContextMenu(tabId, Math.round(x), Math.round(y)).catch(() => {
        openTabContextMenuFallback(tabId, x, y);
      });
      return;
    }
    openTabContextMenuFallback(tabId, x, y);
  }

  function openTabContextMenuFallback(tabId, x, y) {
    const tab = browserState.tabs.find((t) => t.id === tabId);
    if (!tab) return;
    openOverlay('tabctx');
    const menu = $('tabContextMenu');
    const maxLeft = Math.max(8, window.innerWidth - 250);
    const maxTop = Math.max(8, window.innerHeight - 360);
    menu.style.left = `${Math.min(x, maxLeft)}px`;
    menu.style.top = `${Math.min(y, maxTop)}px`;
    menu.style.right = 'auto';

    menu.innerHTML = `
      <button class="menu-item" data-tact="reload">Reload Tab</button>
      <button class="menu-item" data-tact="duplicate">Duplicate Tab</button>
      <button class="menu-item" data-tact="pin">${tab.isPinned ? 'Unpin Tab' : 'Pin Tab'}</button>
      <button class="menu-item" data-tact="mute">${tab.isMuted ? 'Unmute Site' : 'Mute Site'}</button>
      <button class="menu-item" data-tact="sleep">Sleep Tab (Free RAM)</button>
      <div class="menu-sep"></div>
      <button class="menu-item" data-tact="newgroup">Add to New Group...</button>
      ${browserState.groups
        .map(
          (g) =>
            `<button class="menu-item" data-tact="joingroup" data-gid="${esc(g.id)}">Move to "${esc(g.name)}"</button>`
        )
        .join('')}
      ${tab.groupId ? `<button class="menu-item" data-tact="leavegroup">Remove from Group</button>` : ''}
      <div class="menu-sep"></div>
      <button class="menu-item" data-tact="flow">Send Tab to Luma Flow</button>
      <div class="menu-sep"></div>
      <button class="menu-item" data-tact="close">Close Tab</button>
      <button class="menu-item" data-tact="closeOthers">Close Other Tabs</button>
      <button class="menu-item" data-tact="closeRight">Close Tabs to Right</button>
    `;
    menu.classList.remove('hidden');

    menu.querySelectorAll('[data-tact]').forEach((btn) => {
      btn.onclick = async () => {
        const a = btn.dataset.tact;
        closeAllOverlays();
        if (a === 'reload') Api.reloadTab(tabId);
        else if (a === 'duplicate') Api.duplicateTab(tabId);
        else if (a === 'pin') Api.togglePinTab(tabId);
        else if (a === 'mute') Api.toggleMuteTab(tabId);
        else if (a === 'sleep') Api.sleepTab(tabId);
        else if (a === 'joingroup') Api.assignTabGroup(tabId, btn.dataset.gid);
        else if (a === 'leavegroup') Api.assignTabGroup(tabId, null);
        else if (a === 'newgroup') {
          openModal({
            title: 'Create Tab Group',
            bodyHtml: `
              <input id="mNgName" class="text-input" placeholder="Group name (e.g. Work, Gaming)" />
              <select id="mNgColor" class="select-input">
                <option value="blue">Blue</option>
                <option value="cyan">Cyan</option>
                <option value="green">Green</option>
                <option value="purple">Purple</option>
                <option value="orange">Orange</option>
                <option value="pink">Pink</option>
                <option value="yellow">Yellow</option>
                <option value="red">Red</option>
              </select>
            `,
            onSave: async (dlg) => {
              await Api.createTabGroup(
                dlg.querySelector('#mNgName').value.trim() || 'Group',
                dlg.querySelector('#mNgColor').value,
                tabId
              );
            },
          });
        } else if (a === 'flow') {
          await Api.sendFlowText(tab.url, tab.title);
          toast('Sent tab to Luma Flow');
        } else if (a === 'close') Api.closeTab(tabId);
        else if (a === 'closeOthers') Api.closeOtherTabs(tabId);
        else if (a === 'closeRight') Api.closeTabsToRight(tabId);
      };
    });
  }

  function toggleFindBar(forceState = null) {
    findBarOpen = forceState !== null ? forceState : !findBarOpen;
    $('findBar').classList.toggle('hidden', !findBarOpen);
    scheduleSyncInsets();
    if (findBarOpen) {
      $('findInput').focus();
      $('findInput').select();
    }
  }

  async function refreshFlowUI() {
    [flowStatus, flowItems] = await Promise.all([
      Api.getFlowStatus().catch(() => null),
      Api.getFlowItems().catch(() => []),
    ]);

    const connected = !!flowStatus?.cloudConnected;
    const active = !!flowStatus?.cloudActive;
    $('flowLiveDot').classList.toggle('hidden', !connected);
    $('flowClientsBadge').textContent = connected ? 'Cloud Live' : active ? 'Connecting' : 'Setup';

    if (flowPairVisible && flowStatus) {
      if (active && flowStatus.pairUrl) {
        $('flowPairBox').innerHTML = `
          <div class="flow-qr-frame">${flowStatus.qrSvg}</div>
          <div style="font-size:11px;color:var(--text-muted);word-break:break-all">${esc(flowStatus.pairUrl)}</div>
          <div style="display:flex;gap:6px">
            <button id="drCopyPair" class="ghost-btn small">Copy Link</button>
            <button id="drRotateKey" class="ghost-btn small">Rotate Key</button>
          </div>
        `;
        $('flowPairBox').querySelector('#drCopyPair').onclick = () => {
          navigator.clipboard?.writeText(flowStatus.pairUrl);
          toast('Pairing link copied');
        };
        $('flowPairBox').querySelector('#drRotateKey').onclick = async () => {
          await Api.resetFlowCloudKey();
          toast('New E2EE room key generated — re-scan QR on iOS');
          refreshFlowUI();
        };
      } else {
        $('flowPairBox').innerHTML = `
          <div style="font-size:12px;color:var(--text-muted);line-height:1.45">Configure your Cloudflare Relay URL in <strong>luma://flow</strong> to get your QR code.</div>
          <button id="drOpenFlowSetup" class="primary-btn small" style="margin-top:8px">Open Flow Setup</button>
        `;
        $('flowPairBox').querySelector('#drOpenFlowSetup').onclick = () => {
          toggleFlowDrawer(false);
          Api.createTab('luma://flow', false, true, null);
        };
      }
    }

    renderFlowCards($('flowItemsFeed'), flowItems);

    const fpItems = document.getElementById('fpItems');
    if (fpItems) {
      renderFlowCards(fpItems, flowItems);
      const chip = document.getElementById('fpStatusChip');
      if (chip && flowStatus) {
        chip.classList.toggle('live', !!flowStatus.cloudConnected);
        chip.textContent = flowStatus.cloudConnected
          ? 'Cloud Live'
          : flowStatus.cloudActive
            ? 'Connecting...'
            : 'Not Configured';
      }
    } else {
      const tab = activeTab();
      if (tab && tab.url.startsWith('luma://flow')) {
        lastRenderedInternalKey = '';
        updateToolbarForActiveTab();
      }
    }
  }

  const flowImgCache = new Map();

  function renderFlowCards(container, items) {
    if (!container) return;
    if (!items || !items.length) {
      container.innerHTML = `<div style="padding:36px 14px;text-align:center;color:var(--text-muted)">No messages yet.<br/>Send a message, link, or photo here to chat with your phone.</div>`;
      return;
    }

    const myDesktopName = String(settings?.flowDeviceName || '').trim().toLowerCase();
    const ordered = [...items].sort((a, b) => (a.createdAt || 0) - (b.createdAt || 0));

    container.innerHTML = ordered
      .map((it) => {
        const senderL = String(it.senderName || '').trim().toLowerCase();
        const isDesktop = (myDesktopName && senderL === myDesktopName) || (!/iphone|ipad|android|ios|mobile|web companion/.test(senderL) && !!senderL);
        let bubbleClass = 'flow-chat-bubble';
        let body = '';
        if (it.kind === 'link' && /^https?:\/\//i.test(it.content || '')) {
          body = `<a class="flow-chat-link" data-open-link="${esc(it.content)}">${esc(it.title || it.content)}</a><div class="flow-chat-link-sub">${esc(it.content)}</div>`;
        } else if (it.kind === 'image') {
          bubbleClass += ' img-bubble';
          const cachedImg = flowImgCache.get(it.id) || '';
          body = `<img class="flow-img-preview" ${cachedImg ? `src="${cachedImg}"` : `data-flow-img="${esc(it.id)}"`} data-open-file="${esc(it.filePath || '')}" alt="${esc(it.fileName || 'Photo')}" />`;
        } else if (it.kind === 'file') {
          body = `<div class="flow-chat-file"><strong>${esc(it.fileName || it.content)}</strong><span class="flow-chat-size">${fmtSize(it.fileSize)}</span></div>`;
        } else {
          body = `<div class="flow-chat-text">${esc(it.content)}</div>`;
        }

        return `<div class="flow-chat-row ${isDesktop ? 'mine' : ''} ${it.pinned ? 'pinned' : ''}">${!isDesktop ? `<div class="flow-chat-sender">${esc(it.senderName)}</div>` : ''}<div class="${bubbleClass}"><div class="flow-chat-body">${body}</div><div class="flow-chat-time">${it.pinned ? '<span class="flow-chat-pin">Pinned</span>' : ''}<span>${fmtTime(it.createdAt)}</span></div></div><div class="flow-chat-actions">${it.kind === 'link' ? `<button class="ghost-btn small fl-open" data-url="${esc(it.content)}">Open</button>` : ''}${it.kind === 'note' || it.kind === 'link' ? `<button class="ghost-btn small fl-copy" data-txt="${esc(it.content)}">Copy</button>` : ''}${it.kind === 'file' || it.kind === 'image' || it.filePath ? `<button class="ghost-btn small fl-download" data-id="${esc(it.id)}" data-name="${esc(it.fileName || it.content || 'file')}">Download</button>` : ''}${it.filePath ? `<button class="ghost-btn small fl-openfile" data-path="${esc(it.filePath)}">Open</button>` : ''}${it.filePath ? `<button class="ghost-btn small fl-revealfile" data-path="${esc(it.filePath)}">Folder</button>` : ''}<button class="ghost-btn small fl-pin" data-id="${esc(it.id)}">${it.pinned ? 'Unpin' : 'Pin'}</button><button class="ghost-btn small danger fl-del" data-id="${esc(it.id)}">Delete</button></div></div>`;
      })
      .join('');

    container.querySelectorAll('[data-open-link], .fl-open').forEach((el) => {
      el.onclick = () => Api.createTab(el.dataset.openLink || el.dataset.url, false, true, null);
    });
    container.querySelectorAll('.fl-copy').forEach((el) => {
      el.onclick = () => {
        navigator.clipboard?.writeText(el.dataset.txt);
        toast('Copied to clipboard');
      };
    });
    container.querySelectorAll('.fl-download').forEach((el) => {
      el.onclick = async () => {
        const id = el.dataset.id;
        const name = el.dataset.name || 'file';
        if (!id) return;
        const prev = el.textContent;
        el.disabled = true;
        el.textContent = 'Saving...';
        try {
          const savedPath = await Api.downloadFlowItem(id);
          const shortName = String(savedPath || '').split(/[\\/]/).pop() || name;
          toast(`Saved ${shortName} to Downloads`);
        } catch (err) {
          toast(String(err || 'Download failed'));
        } finally {
          el.disabled = false;
          el.textContent = prev || 'Download';
        }
      };
    });
    container.querySelectorAll('.fl-openfile, img[data-open-file]').forEach((el) => {
      const fp = el.dataset.path || el.dataset.openFile;
      if (fp) el.onclick = () => Api.openPath(fp, false);
    });
    container.querySelectorAll('.fl-revealfile').forEach((el) => {
      el.onclick = () => Api.openPath(el.dataset.path, true);
    });
    container.querySelectorAll('.fl-pin').forEach((el) => {
      el.onclick = () => Api.togglePinFlowItem(el.dataset.id);
    });
    container.querySelectorAll('.fl-del').forEach((el) => {
      el.onclick = () => Api.deleteFlowItem(el.dataset.id);
    });

    container.querySelectorAll('img[data-flow-img]').forEach(async (img) => {
      const id = img.dataset.flowImg;
      if (!id) return;
      try {
        const dataUrl = await Api.getFlowFileDataUrl(id);
        if (dataUrl) {
          flowImgCache.set(id, dataUrl);
          img.src = dataUrl;
        }
      } catch (_) {}
    });

    requestAnimationFrame(() => {
      container.scrollTop = container.scrollHeight;
    });
  }

  function closeSideDrawersExcept(keep) {
    if (keep !== 'flow' && flowDrawerOpen) {
      flowDrawerOpen = false;
      $('flowDrawer').classList.add('hidden');
      $('flowBtn').classList.remove('active');
    }
    if (keep !== 'downloads' && downloadsDrawerOpen) {
      downloadsDrawerOpen = false;
      $('downloadsDrawer').classList.add('hidden');
      $('downloadsBtn').classList.remove('active');
    }
    if (keep !== 'gemini' && geminiDrawerOpen) {
      geminiDrawerOpen = false;
      $('geminiDrawer').classList.add('hidden');
      $('geminiBtn').classList.remove('active');
    }
  }

  async function toggleFlowDrawer(forceState = null) {
    const next = forceState !== null ? forceState : !flowDrawerOpen;
    if (next) closeSideDrawersExcept('flow');
    flowDrawerOpen = next;
    $('flowDrawer').classList.toggle('hidden', !flowDrawerOpen);
    $('flowBtn').classList.toggle('active', flowDrawerOpen);
    scheduleSyncInsets();
    if (flowDrawerOpen) {
      await refreshFlowUI();
    }
  }

  async function renderDownloadsDrawer() {
    const feed = $('downloadsDrawerFeed');
    if (!feed) return;
    const items = await Api.getDownloads().catch(() => []);
    if (!items.length) {
      feed.innerHTML = `<div style="padding:36px 14px;text-align:center;color:var(--text-muted)">No downloads yet.</div>`;
      return;
    }
    feed.innerHTML = items
      .slice(0, 30)
      .map(
        (d) => `
      <div class="flow-card" ${d.status === 'downloading' ? `data-dl-live-row="${esc(d.id)}"` : ''}>
        <div class="flow-card-meta">
          <span>${esc(d.status)}</span>
          <span>${fmtTime(d.startedAt)}</span>
        </div>
        <div class="flow-card-body ${d.status !== 'downloading' && !String(d.status || '').includes('blocked') ? 'dld-click' : ''}" data-id="${esc(d.id)}" ${d.status !== 'downloading' && !String(d.status || '').includes('blocked') ? 'style="cursor:pointer"' : ''}>
          <strong>${esc(d.filename)}</strong>
          ${(() => {
            if (d.status !== 'downloading') {
              return `<div style="font-size:11px;color:var(--text-muted);margin-top:2px">${fmtSize(d.sizeBytes)}</div>`;
            }
            const act = activeDownloadsById.get(d.id);
            const { hasPct, pct, text: txt } = Api.downloadProgress(act);
            return `<div class="dl-live-sub" style="font-size:11px;color:var(--text-muted);margin-top:2px">${esc(txt)}</div>
              <div class="dl-page-bar"><div class="dl-page-fill ${hasPct ? '' : 'indet'}" ${hasPct ? `style="width:${pct}%"` : ''}></div></div>`;
          })()}
        </div>
        ${
          d.status === 'downloading'
            ? `<div class="flow-card-actions">
                 <button class="ghost-btn small danger dld-cancel" data-id="${esc(d.id)}">Cancel</button>
               </div>`
            : d.status === 'blocked (malware)'
              ? `<div style="font-size:11px;color:var(--danger)">${esc(d.path)}</div>`
              : (d.status === 'canceled' || d.status === 'failed')
                ? ''
                : `<div class="flow-card-actions">
                     <button class="ghost-btn small dld-open" data-id="${esc(d.id)}" data-path="${esc(d.path)}">Open</button>
                     <button class="ghost-btn small dld-reveal" data-path="${esc(d.path)}">Folder</button>
                   </div>`
        }
      </div>`
      )
      .join('');
    feed.querySelectorAll('.dld-open, .dld-click').forEach((b) => {
      b.onclick = () => Api.openOrRedownload(b.dataset.id).catch((e) => toast(String(e)));
    });
    feed.querySelectorAll('.dld-reveal').forEach((b) => {
      b.onclick = () => Api.openPath(b.dataset.path, true).catch((e) => toast(String(e)));
    });
    feed.querySelectorAll('.dld-cancel').forEach((b) => {
      b.onclick = () => Api.cancelDownload(b.dataset.id).catch(() => {});
    });
  }

  async function toggleDownloadsDrawer(forceState = null) {
    const next = forceState !== null ? forceState : !downloadsDrawerOpen;
    if (next) closeSideDrawersExcept('downloads');
    downloadsDrawerOpen = next;
    $('downloadsDrawer').classList.toggle('hidden', !downloadsDrawerOpen);
    $('downloadsBtn').classList.toggle('active', downloadsDrawerOpen);
    scheduleSyncInsets();
    if (downloadsDrawerOpen) {
      clearDownloadDoneIndicator();
      await renderDownloadsDrawer();
    }
  }

  async function toggleGeminiDrawer(forceState = null) {
    const next = forceState !== null ? forceState : !geminiDrawerOpen;
    if (next) closeSideDrawersExcept('gemini');
    geminiDrawerOpen = next;
    // Keep legacy DOM drawer permanently hidden so YouTube/webpages NEVER jump or reflow!
    $('geminiDrawer').classList.add('hidden');
    $('geminiBtn').classList.toggle('active', geminiDrawerOpen);
    try {
      await Api.setGeminiPanelOpen(geminiDrawerOpen);
    } catch (e) {
      geminiDrawerOpen = false;
      $('geminiBtn').classList.remove('active');
      toast(`Could not open Gemini panel: ${e}`);
    }
  }

  function wireControls() {
    $('overlayBackdrop').addEventListener('click', closeAllOverlays);

    $('titlebarDrag').addEventListener('mousedown', (e) => {
      if (e.button === 0 && (isSearchInputEl(document.activeElement) || preservedSearchFocus)) {
        e.preventDefault();
      }
      if (e.button === 0 && e.detail === 1) Api.windowStartDrag();
    });
    $('titlebarDrag').addEventListener('dblclick', () => Api.windowToggleMaximize());
    $('winMinBtn').onclick = () => Api.windowMinimize();
    $('winMaxBtn').onclick = () => Api.windowToggleMaximize();
    $('winCloseBtn').onclick = () => Api.windowClose();

    $('brandBtn').onclick = () => Api.createTab('luma://newtab', false, true, null);
    $('newTabBtn').onclick = () => Api.createTab('luma://newtab', false, true, null);
    $('vNewTabBtn').onclick = () => Api.createTab('luma://newtab', false, true, null);
    $('vIncognitoBtn').onclick = () => Api.createTab('luma://newtab', true, true, null);
    $('vSleepAllBtn').onclick = async () => {
      const n = await Api.sleepAllBackgroundTabs();
      toast(`Slept ${n} idle tab(s)`);
    };
    $('toggleSidebarBtn').onclick = async () => {
      const nextLayout = settings.tabLayout === 'vertical' ? 'top' : 'vertical';
      await saveSettings({ ...settings, tabLayout: nextLayout });
    };

    $('backBtn').onclick = () => {
      const t = activeTab();
      if (t) Api.goBack(t.id);
    };
    $('forwardBtn').onclick = () => {
      const t = activeTab();
      if (t) Api.goForward(t.id);
    };
    function reloadTabSmart(t) {
      if (!t) return;
      if (isInternalUrl(t.url)) {
        t.isLoading = false;
        const btn = $('reloadBtn');
        if (btn) {
          btn.classList.remove('is-loading');
          btn.title = 'Reload (Ctrl+R)';
        }
        if (t.url.startsWith('luma://flow')) {
          refreshFlowUI();
        } else {
          lastRenderedInternalKey = '';
          updateToolbarForActiveTab();
        }
        return;
      }
      const btn = $('reloadBtn');
      t.isLoading = true;
      t.isSleeping = false;
      if (btn && activeTab()?.id === t.id) {
        btn.classList.add('is-loading');
        btn.title = 'Stop Loading';
      }
      const iconSlot = document.querySelector(`.tab-item[data-tab-id="${CSS.escape(t.id)}"] .tab-icon-slot`);
      if (iconSlot) {
        iconSlot.dataset.iconSig = 'loading';
        iconSlot.innerHTML = '<div class="tab-spinner"></div>';
      }
      Api.reloadTab(t.id);
    }

    $('reloadBtn').onclick = () => {
      const t = activeTab();
      if (!t) return;
      const btn = $('reloadBtn');
      if (t.isLoading || btn.classList.contains('is-loading')) {
        t.isLoading = false;
        btn.classList.remove('is-loading');
        btn.title = 'Reload (Ctrl+R)';
        if (!isInternalUrl(t.url)) Api.stopTab(t.id);
      } else {
        reloadTabSmart(t);
      }
    };
    $('homeBtn').onclick = () => navigateActive(settings?.homepageUrl || 'luma://newtab');

    const omni = $('omniboxInput');
    omni.addEventListener('focus', () => {
      if (!restoringSearchFocus && !pendingSearchRestore) {
        omni.select();
      }
      suppressNextOmniFocusDropdown = false;
    });
    omni.addEventListener('input', () => {
      clearTimeout(omniDebounce);
      omniTypedQuery = omni.value;
      omniSelectedIdx = -1;
      const val = omni.value.trim();
      if (!val) {
        omniSuggestions = [];
        closeAllOverlays();
        return;
      }
      omniDebounce = setTimeout(() => fetchSuggestions(omni.value), 80);
    });
    const previewSelectedOmnibox = () => {
      if (omniSelectedIdx >= 0 && omniSuggestions[omniSelectedIdx]) {
        const s = omniSuggestions[omniSelectedIdx];
        omni.value = s.kind === 'search' ? s.title : (s.url || s.title);
      } else {
        omni.value = omniTypedQuery;
      }
      try {
        omni.setSelectionRange(omni.value.length, omni.value.length);
      } catch (_) {}
    };
    omni.addEventListener('keydown', (e) => {
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        if (omniSuggestions.length) {
          if (omniSelectedIdx === -1) omniTypedQuery = omni.value;
          omniSelectedIdx = omniSelectedIdx + 1 >= omniSuggestions.length ? -1 : omniSelectedIdx + 1;
          previewSelectedOmnibox();
          renderOmniboxDropdown();
        } else if (omni.value.trim()) {
          omniTypedQuery = omni.value;
          fetchSuggestions(omni.value);
        }
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        if (omniSuggestions.length) {
          if (omniSelectedIdx === -1) omniTypedQuery = omni.value;
          omniSelectedIdx = omniSelectedIdx <= -1 ? omniSuggestions.length - 1 : omniSelectedIdx - 1;
          previewSelectedOmnibox();
          renderOmniboxDropdown();
        }
      } else if (e.key === 'Enter') {
        e.preventDefault();
        if (omniSelectedIdx >= 0 && omniSuggestions[omniSelectedIdx]) {
          pickOmniboxSuggestion(omniSelectedIdx);
        } else {
          navigateActive(omni.value);
        }
      } else if (e.key === 'Escape') {
        if (activeOverlay === 'omnibox' || omniSuggestions.length) {
          e.preventDefault();
          omniSuggestions = [];
          omniSelectedIdx = -1;
          closeAllOverlays();
          if (omniTypedQuery) {
            omni.value = omniTypedQuery;
          } else {
            updateToolbarForActiveTab();
          }
        } else {
          closeAllOverlays();
          clearPreservedSearchFocus();
          omni.blur();
          updateToolbarForActiveTab();
        }
      }
    });

    omni.addEventListener('blur', () => {
      if (Date.now() - searchContextMenuAt >= 250) {
        deselectSearchInput(omni, false);
      }
      setTimeout(() => {
        if (activeOverlay === 'omnibox' && document.activeElement !== omni) {
          closeAllOverlays();
        }
      }, 130);
    });

    async function fetchSuggestions(q) {
      const seq = ++omniFetchSeq;
      const trimmed = String(q || '').trim();
      if (!trimmed) return;
      try {
        // Stage 1: instant local history, bookmarks, tabs, & bangs
        const local = await Api.getOmniboxSuggestions(q, false);
        if (seq !== omniFetchSeq || document.activeElement !== omni) return;
        omniSuggestions = local;
        omniSelectedIdx = -1;
        renderOmniboxDropdown();

        // Stage 2: merge live remote search predictions starting from 1 character (matches Chrome / Opera GX)
        if (trimmed.length >= 1) {
          const full = await Api.getOmniboxSuggestions(q, true);
          if (seq !== omniFetchSeq || document.activeElement !== omni) return;
          omniSuggestions = full;
          if (omniSelectedIdx >= omniSuggestions.length) omniSelectedIdx = -1;
          renderOmniboxDropdown();
        }
      } catch (_) {}
    }

    const menuAnchor = (btn, alignRight = true) => {
      const r = btn.getBoundingClientRect();
      return {
        x: Math.round(alignRight ? r.right : r.left),
        y: Math.round(r.bottom + 6),
      };
    };

    const ICON_GACC_SIGNED_OUT = `<span class="ui-ico ui-ico-lg ico-account" aria-hidden="true"></span>`;
    const renderGoogleAccountButton = (gaState) => {
      const btn = $('googleAccountBtn');
      const inner = $('googleAccInner');
      if (!btn || !inner) return;
      const activeEmail = gaState && gaState.activeEmail ? String(gaState.activeEmail).toLowerCase() : '';
      const accounts = Array.isArray(gaState?.accounts) ? gaState.accounts : [];
      const active = activeEmail
        ? accounts.find((a) => String(a.email || '').toLowerCase() === activeEmail)
        : null;

      if (active) {
        const displayName = active.name || active.email || 'Google';
        const initial = String(displayName).trim().slice(0, 1).toUpperCase() || 'G';
        if (active.avatarDataUrl && /^data:image\//i.test(active.avatarDataUrl)) {
          inner.innerHTML = `<img src="${esc(active.avatarDataUrl)}" alt="" class="gacc-avatar-img" />`;
          btn.classList.add('has-photo');
        } else {
          inner.innerHTML = `<span class="gacc-initial">${esc(initial)}</span>`;
          btn.classList.remove('has-photo');
        }
        btn.classList.add('signed-in');
        btn.title = active.email && active.email !== 'signed-in@google' ? `${displayName} (${active.email}) — Google Account` : `${displayName} — Google Account`;
      } else {
        inner.innerHTML = ICON_GACC_SIGNED_OUT;
        btn.classList.remove('signed-in', 'has-photo');
        btn.title = 'Google Account — Sign in or switch accounts';
      }
    };

    Api.getGoogleAccounts()
      .then((ga) => renderGoogleAccountButton(ga))
      .catch(() => renderGoogleAccountButton(null));
    Api.listen('google_accounts:updated', (ev) => renderGoogleAccountButton(ev?.payload ?? ev)).catch(() => {});

    const bindNativeMenuBtn = (el, openFn, alignRight = true) => {
      if (!el) return;
      el.addEventListener('mousedown', (e) => {
        if (e.button !== 0) return;
        e.preventDefault();
        closeAllOverlays();
        const pos = menuAnchor(el, alignRight);
        openFn(pos.x, pos.y);
      });
    };

    bindNativeMenuBtn($('siteSecurityBtn'), (x, y) => Api.showSiteSecurityMenu(x, y).catch(() => {}), false);
    bindNativeMenuBtn($('extensionsBtn'), (x, y) => Api.showExtensionsMenu(x, y).catch(() => Api.createTab('luma://extensions', false, true, null)), true);
    $('zoomBadge').onclick = () => {
      const t = activeTab();
      if (t) Api.setTabZoom(t.id, 1.0);
    };

    $('bookmarkStarBtn').onclick = async () => {
      const t = activeTab();
      if (!t || t.url === 'luma://newtab') return;
      const existing = findMatchingBookmark(t.url);
      if (existing) {
        await Api.deleteBookmark(existing.id);
        toast('Bookmark removed');
      } else {
        await Api.addBookmark(t.title || t.url, t.url, 'Bookmarks Bar');
        toast('Added to Bookmarks Bar');
      }
      await refreshBookmarksBar();
    };

    $('sendToFlowBtn').onclick = async () => {
      const t = activeTab();
      if (!t) return;
      await Api.sendFlowText(t.url, t.title);
      toast('Active tab sent to Luma Flow');
    };

    $('geminiBtn').addEventListener('mousedown', (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      toggleGeminiDrawer();
    });
    bindNativeMenuBtn($('flowBtn'), (x, y) => Api.showFlowMenu(x, y).catch(() => Api.createTab('luma://flow', false, true, null)));
    bindNativeMenuBtn($('downloadsBtn'), (x, y) => {
      clearDownloadDoneIndicator();
      Api.showDownloadsMenu(x, y).catch(() => Api.createTab('luma://downloads', false, true, null));
    });
    bindNativeMenuBtn($('googleAccountBtn'), (x, y) => Api.showGoogleAccountMenu(x, y).catch(() => {}));
    bindNativeMenuBtn($('menuBtn'), (x, y) => Api.showChromeMenu(x, y).catch(() => openChromeMenu()));

    $('dlDrawerClearBtn').onclick = async () => {
      await Api.clearDownloads();
      toast('Downloads list cleared');
      renderDownloadsDrawer();
    };
    $('dlDrawerCloseBtn').onclick = () => toggleDownloadsDrawer(false);
    $('dlDrawerOpenDirBtn').onclick = () => Api.openPath(settings.downloadDir, false);
    $('dlDrawerFullBtn').onclick = () => {
      toggleDownloadsDrawer(false);
      Api.createTab('luma://downloads', false, true, null);
    };

    $('geminiCloseBtn').onclick = () => toggleGeminiDrawer(false);
    $('geminiReloadBtn').onclick = () => Api.reloadGeminiPanel();
    $('geminiOpenTabBtn').onclick = () => {
      toggleGeminiDrawer(false);
      const gmUrl = 'https:' + '//gemini.google.com/app';
      Api.createTab(gmUrl, false, true, null);
    };

    const gemHandle = $('geminiResizeHandle');
    if (gemHandle) {
      gemHandle.addEventListener('mousedown', (e) => {
        e.preventDefault();
        gemHandle.classList.add('dragging');
        const onMove = (ev) => {
          const nextW = Math.max(320, Math.min(760, window.innerWidth - ev.clientX));
          geminiWidthPx = nextW;
          $('geminiDrawer').style.width = `${nextW}px`;
          scheduleSyncInsets();
        };
        const onUp = () => {
          gemHandle.classList.remove('dragging');
          window.removeEventListener('mousemove', onMove);
          window.removeEventListener('mouseup', onUp);
        };
        window.addEventListener('mousemove', onMove);
        window.addEventListener('mouseup', onUp);
      });
    }

    $('installExtBtn').onclick = async () => {
      const t = activeTab();
      if (!t) return;
      const btn = $('installExtBtn');
      btn.disabled = true;
      btn.textContent = 'Installing...';
      try {
        const res = await Api.installChromeWebstoreExtension(t.url);
        toast(res.message);
      } catch (err) {
        toast(String(err));
      } finally {
        btn.disabled = false;
        btn.textContent = '+ Install in Luma';
      }
    };

    document.addEventListener(
      'contextmenu',
      (e) => {
        if (isSearchInputEl(e.target)) {
          searchContextMenuAt = Date.now();
        }
      },
      true
    );

    // Clicking inside the webpage webview blurs chrome -> dismiss floating dropdown/menus cleanly
    window.addEventListener('blur', () => {
      if (activeOverlay === 'omnibox' || activeOverlay === 'menu') {
        closeAllOverlays();
      }
      // Keep selection alive briefly if user right-clicked inside the search bar to open Copy menu
      if (Date.now() - searchContextMenuAt < 250) {
        return;
      }
      // If chrome lost focus while the OS window is still focused, user clicked a webpage tab webview
      setTimeout(() => {
        if (windowHasOsFocus && !document.hasFocus()) {
          clearAllSearchSelections(true);
          clearPreservedSearchFocus();
        }
      }, 45);
    });

    window.addEventListener('focus', () => {
      if (pendingSearchRestore) {
        applyPendingSearchRestore();
      }
    });

    document.addEventListener(
      'mousedown',
      (e) => {
        const t = e.target;
        // Clicking empty titlebar keeps search bar focus/restoration intact for window dragging
        if (t && t.closest && t.closest('#titlebarDrag')) return;

        if (pendingSearchRestore) {
          // Clicking directly inside the search input lets native click place the caret
          if (t && t.id === pendingSearchRestore.id) {
            pendingSearchRestore = null;
            clearBlurredSearchVisuals();
            return;
          }
          clearAllSearchSelections(true);
          clearPreservedSearchFocus();
          return;
        }

        if (isSearchInputEl(document.activeElement)) {
          const active = document.activeElement;
          const wrap = searchWrapperFor(active);
          const insideSearch = (wrap && t && wrap.contains(t)) || (t && t.closest && t.closest('#omniboxDropdown'));
          if (!insideSearch) {
            clearPreservedSearchFocus();
            deselectSearchInput(active, true);
          }
        }
      },
      true
    );

    document.addEventListener('focusin', (e) => {
      if (isSearchInputEl(e.target)) {
        clearBlurredSearchVisuals();
        preservedSearchFocus = captureSearchState(e.target);
        Api.setSearchBarFocused?.(true).catch(() => {});
      } else {
        clearAllSearchSelections(false);
        clearPreservedSearchFocus();
      }
    });

    document.addEventListener('focusout', (e) => {
      if (!isSearchInputEl(e.target)) return;
      if (e.relatedTarget || (windowHasOsFocus && document.hasFocus())) {
        deselectSearchInput(e.target, false);
        clearPreservedSearchFocus();
      } else if (hasSearchSelection(e.target)) {
        deselectSearchInput(e.target, true);
        clearPreservedSearchFocus();
      } else {
        preservedSearchFocus = captureSearchState(e.target) || preservedSearchFocus;
      }
    });

    for (const evName of ['keyup', 'mouseup', 'select', 'input']) {
      document.addEventListener(evName, () => {
        if (isSearchInputEl(document.activeElement)) {
          preservedSearchFocus = captureSearchState(document.activeElement);
        }
      });
    }

    $('findInput').addEventListener('keydown', (e) => {
      const t = activeTab();
      if (e.key === 'Enter' && t) Api.findInTab(t.id, $('findInput').value, e.shiftKey);
      if (e.key === 'Escape') toggleFindBar(false);
    });
    $('findNextBtn').onclick = () => {
      const t = activeTab();
      if (t) Api.findInTab(t.id, $('findInput').value, false);
    };
    $('findPrevBtn').onclick = () => {
      const t = activeTab();
      if (t) Api.findInTab(t.id, $('findInput').value, true);
    };
    $('findCloseBtn').onclick = () => toggleFindBar(false);

    $('flowCloseBtn').onclick = () => toggleFlowDrawer(false);
    $('flowFullPageBtn').onclick = () => {
      toggleFlowDrawer(false);
      Api.createTab('luma://flow', false, true, null);
    };
    $('flowPairToggleBtn').onclick = async () => {
      flowPairVisible = !flowPairVisible;
      $('flowPairBox').classList.toggle('hidden', !flowPairVisible);
      if (flowPairVisible) await refreshFlowUI();
    };
    $('flowSendCurrentTabBtn').onclick = async () => {
      const t = activeTab();
      if (!t) return;
      await Api.sendFlowText(t.url, t.title);
      toast('Tab sent to Flow');
    };
    const sendDrawerText = async () => {
      const txt = $('flowTextInput').value.trim();
      if (!txt) return;
      $('flowTextInput').value = '';
      await Api.sendFlowText(txt, null);
    };
    $('flowSendBtn').onclick = sendDrawerText;
    $('flowTextInput').addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && !e.shiftKey) {
        e.preventDefault();
        sendDrawerText();
      }
    });
    $('flowAttachBtn').onclick = () => $('flowFileInput').click();
    const uploadDesktopFlowFiles = async (fileList) => {
      for (const f of Array.from(fileList || [])) {
        try {
          if (f.size >= 4 * 1024 * 1024) {
            toast(`Sending ${f.name} (${fmtSize(f.size)})...`);
          }
          await Api.sendFlowFile(f);
          if (f.size >= 4 * 1024 * 1024) {
            toast(`Sent ${f.name} to Flow`);
          }
        } catch (err) {
          toast(String(err || `Failed to send ${f.name}`));
        }
      }
    };

    $('flowFileInput').onchange = async (e) => {
      const files = Array.from(e.target.files || []);
      e.target.value = '';
      await uploadDesktopFlowFiles(files);
    };

    $('flowDrawer').addEventListener('dragover', (e) => e.preventDefault());
    $('flowDrawer').addEventListener('drop', async (e) => {
      e.preventDefault();
      await uploadDesktopFlowFiles(e.dataTransfer?.files);
    });

    window.addEventListener('keydown', async (e) => {
      const mod = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();
      const cur = activeTab();

      if (e.key === 'F11') {
        e.preventDefault();
        Api.windowToggleFullscreen();
      } else if (e.key === 'F12') {
        e.preventDefault();
        Api.toggleDevtools(cur && !isInternalUrl(cur.url) ? cur.id : null);
      } else if (e.key === 'F5' || (mod && key === 'r')) {
        e.preventDefault();
        if (cur) reloadTabSmart(cur);
      } else if (e.key === 'Escape') {
        if (activeOverlay) closeAllOverlays();
        else if (findBarOpen) toggleFindBar(false);
      } else if (mod && !e.shiftKey && key === 't') {
        e.preventDefault();
        Api.createTab('luma://newtab', false, true, null);
      } else if (mod && e.shiftKey && key === 'n') {
        e.preventDefault();
        Api.createTab('luma://newtab', true, true, null);
      } else if (mod && e.shiftKey && key === 't') {
        e.preventDefault();
        Api.reopenClosedTab();
      } else if (mod && !e.shiftKey && key === 'w') {
        e.preventDefault();
        if (cur) Api.closeTab(cur.id);
      } else if ((mod && key === 'l') || (e.altKey && key === 'd')) {
        e.preventDefault();
        $('omniboxInput').focus();
        $('omniboxInput').select();
      } else if (mod && !e.shiftKey && key === 'f') {
        e.preventDefault();
        toggleFindBar(true);
      } else if (mod && e.shiftKey && key === 'g') {
        e.preventDefault();
        toggleGeminiDrawer();
      } else if (mod && e.shiftKey && key === 'f') {
        e.preventDefault();
        Api.createTab('luma://flow', false, true, null);
      } else if (mod && e.shiftKey && key === 'b') {
        e.preventDefault();
        const nextLayout = settings.tabLayout === 'vertical' ? 'top' : 'vertical';
        await saveSettings({ ...settings, tabLayout: nextLayout });
      } else if (mod && !e.shiftKey && key === 'd') {
        e.preventDefault();
        $('bookmarkStarBtn').click();
      } else if (mod && !e.shiftKey && key === 'h') {
        e.preventDefault();
        Api.createTab('luma://history', false, true, null);
      } else if (mod && !e.shiftKey && key === 'j') {
        e.preventDefault();
        Api.createTab('luma://downloads', false, true, null);
      } else if (mod && e.shiftKey && key === 'o') {
        e.preventDefault();
        Api.createTab('luma://bookmarks', false, true, null);
      } else if (mod && key === ',') {
        e.preventDefault();
        Api.createTab('luma://settings', false, true, null);
      } else if (mod && key === 'p') {
        e.preventDefault();
        if (cur) Api.printTab(cur.id);
      } else if (mod && (key === '=' || key === '+')) {
        e.preventDefault();
        if (cur) Api.setTabZoom(cur.id, (cur.zoom || 1) + 0.1);
      } else if (mod && key === '-') {
        e.preventDefault();
        if (cur) Api.setTabZoom(cur.id, (cur.zoom || 1) - 0.1);
      } else if (mod && key === '0') {
        e.preventDefault();
        if (cur) Api.setTabZoom(cur.id, 1.0);
      } else if (mod && e.key === 'Tab') {
        e.preventDefault();
        if (browserState.tabs.length > 1 && cur) {
          const idx = browserState.tabs.findIndex((t) => t.id === cur.id);
          const nextIdx = e.shiftKey
            ? (idx - 1 + browserState.tabs.length) % browserState.tabs.length
            : (idx + 1) % browserState.tabs.length;
          Api.activateTab(browserState.tabs[nextIdx].id);
        }
      } else if (mod && key >= '1' && key <= '9') {
        e.preventDefault();
        const n = parseInt(key, 10);
        const target = n === 9 ? browserState.tabs[browserState.tabs.length - 1] : browserState.tabs[n - 1];
        if (target) Api.activateTab(target.id);
      } else if (e.altKey && e.key === 'ArrowLeft') {
        e.preventDefault();
        if (cur) Api.goBack(cur.id);
      } else if (e.altKey && e.key === 'ArrowRight') {
        e.preventDefault();
        if (cur) Api.goForward(cur.id);
      }
    });

    const ro = new ResizeObserver(() => scheduleSyncInsets());
    ro.observe($('topChrome'));
    ro.observe($('verticalSidebar'));
    ro.observe($('flowDrawer'));
    window.addEventListener('resize', scheduleSyncInsets);
  }

  async function init() {
    wireControls();

    // Register Tauri event listeners BEFORE initial snapshot fetch to eliminate startup race conditions
    await Api.listen('browser:state', (ev) => applyBrowserState(ev.payload));
    await Api.listen('settings:updated', (ev) => applySettings(ev.payload));
    await Api.listen('flow:updated', () => refreshFlowUI());
    await Api.listen('ui:reload_internal', (ev) => {
      const t = (browserState.tabs || []).find((x) => x.id === ev.payload) || activeTab();
      if (t && isInternalUrl(t.url)) {
        t.isLoading = false;
        $('reloadBtn')?.classList.remove('is-loading');
        if (t.url.startsWith('luma://flow')) refreshFlowUI();
        else { lastRenderedInternalKey = ''; updateToolbarForActiveTab(); }
      }
    });
    await Api.listen('ui:toast', (ev) => {
      if (ev.payload) toast(String(ev.payload));
    });
    await Api.listen('ui:toggle_gemini', () => toggleGeminiDrawer());
    await Api.listen('ui:open_gemini', () => {
      if (!geminiDrawerOpen) toggleGeminiDrawer(true);
    });
    await Api.listen('gemini:state', (ev) => {
      const st = ev.payload;
      if (st && typeof st.open === 'boolean') {
        geminiDrawerOpen = st.open;
        $('geminiDrawer').classList.add('hidden');
        $('geminiBtn').classList.toggle('active', geminiDrawerOpen);
      }
    });
    await Api.listen('ui:prompt_new_group', (ev) => {
      if (ev.payload) openNewTabGroupModal(String(ev.payload));
    });
    await Api.listen('ui:toggle_find', () => toggleFindBar(true));
    await Api.listen('omnibox:picked', () => {
      omniSuggestions = [];
      omniSelectedIdx = -1;
      closeAllOverlays();
      clearPreservedSearchFocus();
      $('omniboxInput')?.blur();
    });
    await Api.listen('window:focus_changed', (ev) => {
      const focused = !!ev.payload;
      windowHasOsFocus = focused;
      if (!focused) {
        pendingSearchRestore = null;
        const active = isSearchInputEl(document.activeElement)
          ? document.activeElement
          : preservedSearchFocus
            ? document.getElementById(preservedSearchFocus.id)
            : null;
        if (active) {
          const isStartupNewTab =
            Date.now() - appBootAt < 1500 &&
            (!activeTab() || activeTab().url === 'luma://newtab');
          if (hasSearchSelection(active) && !isStartupNewTab) {
            deselectSearchInput(active, true);
            clearPreservedSearchFocus();
          } else {
            preservedSearchFocus = captureSearchState(active) || preservedSearchFocus;
            if (!isStartupNewTab) {
              searchWrapperFor(active)?.classList.add('window-blurred-focus');
            }
            Api.setSearchBarFocused?.(true).catch(() => {});
          }
        }
        return;
      }

      clearBlurredSearchVisuals();
      if (!preservedSearchFocus) return;
      pendingSearchRestore = { ...preservedSearchFocus };
      requestAnimationFrame(() => {
        applyPendingSearchRestore();
      });
      setTimeout(() => {
        if (pendingSearchRestore) {
          if (document.hasFocus()) {
            applyPendingSearchRestore();
          } else {
            clearPreservedSearchFocus();
          }
        }
      }, 80);
    });

    document.addEventListener(
      'pointerdown',
      (e) => {
        if (!e.target?.closest?.('#omniboxWrap')) {
          userInteractedOutsideOmni = true;
        }
      },
      true
    );

    const registrableDomainOf = (rawUrl) => {
      try {
        const u = new URL(rawUrl);
        if (u.protocol !== 'https:' && u.protocol !== 'http:') return '';
        const h = (u.hostname || '').toLowerCase().replace(/^www\./, '');
        if (!h || h === 'localhost' || /^\d+\.\d+\.\d+\.\d+$/.test(h)) return h;
        const parts = h.split('.');
        if (parts.length <= 2) return h;
        const last2 = parts.slice(-2).join('.');
        const multiTlds = new Set(['co.uk', 'org.uk', 'gov.uk', 'ac.uk', 'com.au', 'net.au', 'co.jp', 'com.br', 'com.mx', 'co.nz', 'co.za', 'com.sg', 'com.hk', 'co.in']);
        if (multiTlds.has(last2) && parts.length >= 3) {
          return parts.slice(-3).join('.');
        }
        return last2;
      } catch (_) {
        return '';
      }
    };

    const refreshSavedLoginsCache = async () => {
      try {
        cachedLogins = (await Api.getLogins('')) || [];
      } catch (_) {
        cachedLogins = [];
      }
      updatePasswordKeyButton();
    };

    const getMatchingLoginsForTab = (tab) => {
      if (!tab || !tab.url || isInternalUrl(tab.url)) return [];
      const tabReg = registrableDomainOf(tab.url);
      if (!tabReg) return [];
      return cachedLogins.filter((l) => registrableDomainOf(l.url) === tabReg);
    };

    updatePasswordKeyButton = () => {
      const btn = $('passwordKeyBtn');
      if (!btn) return;
      const tab = activeTab();
      const matches = getMatchingLoginsForTab(tab);
      if (matches.length > 0) {
        btn.classList.remove('hidden');
        btn.classList.add('has-logins');
        btn.title = `${matches.length} saved login${matches.length > 1 ? 's' : ''} for this site — click to autofill`;
      } else {
        btn.classList.add('hidden');
        btn.classList.remove('has-logins');
      }
    };

    const hidePasswordSaveBar = () => {
      pendingSavePrompt = null;
      const bar = $('passwordSaveBar');
      if (bar) bar.classList.add('hidden');
      scheduleSyncInsets();
    };

    const showPasswordSaveBar = (payload) => {
      if (!payload || !payload.password) return;
      pendingSavePrompt = payload;
      const bar = $('passwordSaveBar');
      const titleEl = $('pwSaveTitle');
      const userEl = $('pwSaveUser');
      const passEl = $('pwSavePass');
      const confirmBtn = $('pwSaveConfirmBtn');
      if (!bar || !titleEl || !userEl || !passEl || !confirmBtn) return;
      const hostLabel = payload.host || payload.registrableDomain || 'this site';
      titleEl.textContent = payload.isUpdate
        ? `Update password for ${hostLabel}?`
        : `Save password for ${hostLabel}?`;
      userEl.value = payload.username || '';
      passEl.value = payload.password || '';
      confirmBtn.textContent = payload.isUpdate ? 'Update' : 'Save';
      bar.classList.remove('hidden');
      scheduleSyncInsets();
    };

    $('pwSaveDismissBtn')?.addEventListener('click', hidePasswordSaveBar);
    $('pwSaveConfirmBtn')?.addEventListener('click', async () => {
      if (!pendingSavePrompt) return;
      const userVal = ($('pwSaveUser')?.value || '').trim();
      const passVal = $('pwSavePass')?.value || '';
      if (!passVal) {
        toast('Password cannot be empty');
        return;
      }
      try {
        await Api.saveLogin(
          pendingSavePrompt.existingId || null,
          pendingSavePrompt.url || '',
          userVal,
          passVal,
          ''
        );
        toast(pendingSavePrompt.isUpdate ? 'Password updated in Luma Vault' : 'Password saved to Luma Vault');
        hidePasswordSaveBar();
        await refreshSavedLoginsCache();
      } catch (err) {
        toast(`Could not save password: ${err}`);
      }
    });

    $('passwordKeyBtn')?.addEventListener('mousedown', (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      const tab = activeTab();
      if (!tab) return;
      const matches = getMatchingLoginsForTab(tab);
      if (!matches.length) return;
      if (matches.length === 1) {
        Api.autofillLoginInTab(tab.id, matches[0].id)
          .then(() => toast(`Autofilled ${matches[0].username || 'saved login'}`))
          .catch((err) => toast(`Autofill failed: ${err}`));
        return;
      }
      const r = e.currentTarget.getBoundingClientRect();
      openContextMenu(
        Math.round(r.left),
        Math.round(r.bottom + 6),
        [
          ...matches.map((m) => ({
            label: `Fill ${m.username || '(no username)'}`,
            onClick: () =>
              Api.autofillLoginInTab(tab.id, m.id)
                .then(() => toast(`Autofilled ${m.username || 'saved login'}`))
                .catch((err) => toast(`Autofill failed: ${err}`)),
          })),
          { sep: true },
          {
            label: 'Manage Passwords...',
            onClick: () => Api.createTab('luma://passwords', false, true, null),
          },
        ]
      );
    });

    await Api.listen('vault:prompt_save', (ev) => {
      showPasswordSaveBar(ev.payload);
    });
    await Api.listen('favicons:updated', (ev) => {
      const p = ev.payload;
      if (p && p.host && p.dataUrl) {
        rememberFavicon(p.host, p.dataUrl);
        applyLiveFaviconToDom(p.host, p.dataUrl);
      }
    });
    await Api.listen('extensions:updated', () => {
      refreshExtensionsToolbar();
      const tab = activeTab();
      if (tab && tab.url.startsWith('luma://extensions')) {
        lastRenderedInternalKey = '';
        updateToolbarForActiveTab();
      }
    });
    const DL_RING_CIRC = 2 * Math.PI * 14;
    const updateDownloadRing = (activeCount, percent) => {
      const btn = $('downloadsBtn');
      const arc = $('dlProgressArc');
      if (!btn || !arc) return;
      if (activeCount > 0) {
        clearTimeout(dlFlashTimer);
        btn.classList.remove('dl-done-flash');
        btn.classList.add('is-downloading');
        if (typeof percent === 'number' && !Number.isNaN(percent)) {
          btn.classList.remove('dl-indet');
          const clamped = Math.max(4, Math.min(100, percent));
          arc.style.strokeDasharray = `${DL_RING_CIRC.toFixed(2)}`;
          arc.style.strokeDashoffset = `${(DL_RING_CIRC * (1 - clamped / 100)).toFixed(2)}`;
        } else {
          btn.classList.add('dl-indet');
          arc.style.strokeDasharray = `${(DL_RING_CIRC * 0.36).toFixed(2)} ${DL_RING_CIRC.toFixed(2)}`;
          arc.style.strokeDashoffset = '0';
        }
      } else {
        btn.classList.remove('is-downloading', 'dl-indet');
        arc.style.strokeDasharray = `${DL_RING_CIRC.toFixed(2)}`;
        arc.style.strokeDashoffset = `${DL_RING_CIRC.toFixed(2)}`;
      }
    };

    const patchLiveDownloadBars = () => {
      let needsFullRefresh = false;
      document.querySelectorAll('[data-dl-live-row]').forEach((row) => {
        const id = row.dataset.dlLiveRow;
        const act = activeDownloadsById.get(id);
        if (!act) {
          needsFullRefresh = true;
          return;
        }
        const { hasPct, pct, text } = Api.downloadProgress(act);
        const fill = row.querySelector('.dl-page-fill');
        if (fill) {
          fill.classList.toggle('indet', !hasPct);
          fill.style.width = hasPct ? `${pct}%` : '';
        }
        const sub = row.querySelector('.dl-live-sub');
        if (sub) sub.textContent = text;
      });
      if (needsFullRefresh) {
        if (downloadsDrawerOpen) renderDownloadsDrawer();
        const tab = activeTab();
        if (tab && tab.url.startsWith('luma://downloads')) {
          lastRenderedInternalKey = '';
          updateToolbarForActiveTab();
        }
      }
    };

    await Api.listen('downloads:progress', (ev) => {
      const p = ev?.payload || {};
      activeDownloadsById.clear();
      if (Array.isArray(p.items)) {
        for (const it of p.items) {
          if (it && it.id) activeDownloadsById.set(it.id, it);
        }
      }
      updateDownloadRing(Number(p.activeCount || 0), p.percent);
      patchLiveDownloadBars();
    });

    await Api.listen('app:confirm_close_downloading', (ev) => {
      const count = Number(ev?.payload?.count || 1);
      const label = count === 1 ? '1 active download is' : `${count} active downloads are`;
      openModal({
        title: 'Download in progress',
        bodyHtml: `<p style="margin:0;color:var(--text-muted);line-height:1.5">${esc(label)} still in progress. Closing Luma now will cancel ${count === 1 ? 'it' : 'them'}.</p>`,
        saveLabel: 'Exit Anyway',
        cancelLabel: 'Keep Downloading',
        danger: true,
        onSave: () => {
          Api.forceCloseApp().catch(() => {});
        },
      });
    });

    await Api.listen('downloads:seen', () => {
      clearDownloadDoneIndicator();
    });

    await Api.listen('downloads:updated', (ev) => {
      const d = ev.payload;
      const dlBtn = $('downloadsBtn');
      const dlDot = $('downloadsActiveDot');
      if (d && d.status === 'downloading') {
        clearTimeout(dlDotTimer);
        dlDotTimer = null;
        if (dlDot) {
          dlDot.classList.remove('hidden', 'done');
          dlDot.classList.add('active');
        }
        const curTabDl = activeTab();
        const alreadyOnDlView =
          downloadsDrawerOpen || !!(curTabDl && curTabDl.url.startsWith('luma://downloads'));
        if (dlBtn && !alreadyOnDlView && settings?.autoOpenDownloadsPanel !== false) {
          const r = dlBtn.getBoundingClientRect();
          Api.showDownloadsMenu(Math.round(r.right), Math.round(r.bottom + 6), true).catch(() => {});
        }
      } else if (d && d.status === 'blocked (malware)') {
        clearDownloadDoneIndicator();
        if (dlDot) dlDot.classList.add('hidden');
        toast(`Blocked dangerous download: ${d.filename}`);
      } else if (d && d.status === 'completed') {
        if (d.id) activeDownloadsById.delete(d.id);
        if (activeDownloadsById.size === 0) {
          updateDownloadRing(0, null);
        }
        const curTab = activeTab();
        const alreadyViewingDownloads =
          downloadsDrawerOpen || !!(curTab && curTab.url.startsWith('luma://downloads'));
        if (!alreadyViewingDownloads) {
          if (dlBtn) {
            dlBtn.classList.add('dl-done-flash');
            clearTimeout(dlFlashTimer);
            dlFlashTimer = setTimeout(() => {
              dlBtn.classList.remove('dl-done-flash');
              dlFlashTimer = null;
            }, 2400);
          }
          if (dlDot) {
            dlDot.classList.remove('hidden', 'active');
            dlDot.classList.add('done');
            clearTimeout(dlDotTimer);
            dlDotTimer = setTimeout(() => {
              dlDot.classList.remove('done');
              if (activeDownloadsById.size === 0) dlDot.classList.add('hidden');
              dlDotTimer = null;
            }, 6000);
          }
        } else {
          clearDownloadDoneIndicator();
        }
        if (dlBtn && settings?.autoOpenDownloadsPanel !== false) {
          const r = dlBtn.getBoundingClientRect();
          Api.showDownloadsMenu(Math.round(r.right), Math.round(r.bottom + 6), true).catch(() => {});
        }
      } else if (d && (d.status === 'failed' || d.status === 'canceled')) {
        clearDownloadDoneIndicator();
        if (dlDot && activeDownloadsById.size === 0) dlDot.classList.add('hidden');
      }
      if (downloadsDrawerOpen) renderDownloadsDrawer();
      const tab = activeTab();
      if (tab && tab.url.startsWith('luma://downloads')) {
        lastRenderedInternalKey = '';
        updateToolbarForActiveTab();
      }
    });

    const [loadedSettings, initialState] = await Promise.all([
      Api.getSettings(),
      Api.getBrowserState(),
    ]);
    applySettings(loadedSettings);
    const shortcutUrls = (loadedSettings?.ntpShortcuts || []).map((sc) => sc.url);
    await Promise.all([
      primeFavicons(shortcutUrls),
      refreshBookmarksBar().then(() => primeFavicons(bookmarks.map((b) => b.url))),
      refreshExtensionsToolbar(),
      refreshSavedLoginsCache(),
    ]);
    applyBrowserState(initialState);
    await refreshFlowUI();

    if (!initialState.tabs || initialState.tabs.length === 0) {
      setTimeout(async () => {
        if (!browserState.tabs || browserState.tabs.length === 0) {
          const retry = await Api.getBrowserState().catch(() => null);
          if (retry && retry.tabs && retry.tabs.length > 0) applyBrowserState(retry);
        }
      }, 220);
    }
  }

  init().catch((err) => {
    console.error('Luma init error:', err);
  });
})();

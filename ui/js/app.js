(function () {
  const Api = window.VeloApi;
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
  let shieldWhitelist = [];
  let flowItems = [];
  let flowStatus = null;

  let flowDrawerOpen = false;
  let downloadsDrawerOpen = false;
  let geminiDrawerOpen = false;
  let flowPairVisible = false;
  let lastActiveTabId = null;
  let suppressNextOmniFocusDropdown = false;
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
    return String(url || '').startsWith('velo://');
  }

  function toast(msg) {
    const el = document.createElement('div');
    el.className = 'toast';
    el.textContent = msg;
    $('toastStack').appendChild(el);
    setTimeout(() => el.remove(), 2600);
  }

  function applySettings(next) {
    settings = next;
    let effectiveTheme = next.theme || 'dark';
    if (effectiveTheme === 'system') {
      effectiveTheme = window.matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
    }
    document.documentElement.setAttribute('data-theme', effectiveTheme);
    document.documentElement.style.setProperty('--accent', next.accentColor || '#4f8cff');

    const appEl = $('app');
    appEl.classList.toggle('compact', !!next.compactMode);
    appEl.classList.toggle('layout-vertical', next.tabLayout === 'vertical');
    appEl.classList.toggle('layout-top', next.tabLayout !== 'vertical');

    $('verticalSidebar').classList.toggle('hidden', next.tabLayout !== 'vertical');
    $('bookmarksBar').classList.toggle('hidden', !next.showBookmarksBar);
    $('homeBtn').classList.toggle('hidden', !next.showHomeButton);
    $('windowControls').classList.toggle('hidden-decor', !!next.useSystemTitlebar);

    scheduleSyncInsets();
  }

  async function saveSettings(next) {
    const saved = await Api.updateSettings(next);
    applySettings(saved);
    return saved;
  }

  let insetRaf = null;
  function scheduleSyncInsets() {
    if (insetRaf) cancelAnimationFrame(insetRaf);
    insetRaf = requestAnimationFrame(() => {
      insetRaf = null;
      const chromeTop = $('topChrome').getBoundingClientRect().height;
      let top = chromeTop;
      const left = !$('verticalSidebar').classList.contains('hidden')
        ? $('verticalSidebar').getBoundingClientRect().width
        : 0;

      let right = 0;
      if (flowDrawerOpen) right = $('flowDrawer').getBoundingClientRect().width;
      else if (downloadsDrawerOpen) right = $('downloadsDrawer').getBoundingClientRect().width;
      else if (geminiDrawerOpen) right = $('geminiDrawer').getBoundingClientRect().width;

      let overlayActive = false;
      if (activeOverlay === 'modal' || activeOverlay === 'tabctx') {
        overlayActive = true;
      } else if (activeOverlay === 'menu') {
        const mr = $('chromeMenu').getBoundingClientRect();
        if (mr.width > 0) right = Math.max(right, Math.ceil(window.innerWidth - mr.left + 8));
      } else if (activeOverlay === 'shield') {
        const sr = $('shieldPopover').getBoundingClientRect();
        if (sr.width > 0) right = Math.max(right, Math.ceil(window.innerWidth - sr.left + 8));
      } else if (activeOverlay === 'omnibox') {
        const dr = $('omniboxDropdown').getBoundingClientRect();
        if (dr.height > 0) top = Math.max(chromeTop, Math.ceil(dr.bottom + 6));
      }

      const geminiHeaderHeight = geminiDrawerOpen
        ? $('geminiDrawerHead').getBoundingClientRect().height
        : 0;

      Api.setLayoutInsets({
        top,
        left,
        right,
        bottom: 0,
        overlayActive,
        panelTop: chromeTop,
        geminiOpen: geminiDrawerOpen,
        geminiWidth: geminiDrawerOpen ? $('geminiDrawer').getBoundingClientRect().width : 0,
        geminiHeaderHeight,
      }).catch(() => {});
    });
  }

  function closeAllOverlays() {
    activeOverlay = null;
    $('overlayBackdrop').classList.add('hidden');
    $('overlayBackdrop').classList.remove('modal-backdrop');
    $('omniboxDropdown').classList.add('hidden');
    $('chromeMenu').classList.add('hidden');
    $('shieldPopover').classList.add('hidden');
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

  function openModal({ title, bodyHtml, saveLabel = 'Save', onSave }) {
    openOverlay('modal');
    const dlg = $('modalDialog');
    dlg.innerHTML = `
      <h3>${esc(title)}</h3>
      <div style="display:flex;flex-direction:column;gap:8px">${bodyHtml}</div>
      <div class="modal-actions">
        <button class="ghost-btn" id="mCancelBtn">Cancel</button>
        <button class="primary-btn" id="mSaveBtn">${esc(saveLabel)}</button>
      </div>
    `;
    dlg.classList.remove('hidden');
    dlg.querySelector('#mCancelBtn').onclick = () => closeAllOverlays();
    dlg.querySelector('#mSaveBtn').onclick = async () => {
      try {
        await onSave(dlg);
      } finally {
        closeAllOverlays();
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
    };
  }

  function renderTabs() {
    const groupsById = new Map((browserState.groups || []).map((g) => [g.id, g]));
    const renderedGroupHeaders = new Set();

    const buildTabListHtml = () => {
      const chunks = [];
      for (const tab of browserState.tabs) {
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

        let iconHtml = '';
        if (tab.isLoading) {
          iconHtml = `<div class="tab-spinner"></div>`;
        } else if (tab.isIncognito) {
          iconHtml = `<div class="tab-favicon" title="Incognito">&#128374;</div>`;
        } else if (tab.favicon) {
          iconHtml = `<div class="tab-favicon"><img class="hide-on-err" src="${esc(tab.favicon)}" alt="" /></div>`;
        } else if (String(tab.url || '').startsWith('velo://flow')) {
          iconHtml = `<div class="tab-favicon"><svg viewBox="0 0 24 24" width="15" height="15" fill="none"><rect width="24" height="24" rx="6" fill="#0ea5e9"/><path d="M5.5 13.6C7.7 7.6 13 6.8 17.5 10M17.5 10L14.5 9.8M17.5 10L16.9 7.2" stroke="#fff" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/><path d="M18.5 10.4C16.3 16.4 11 17.2 6.5 14M6.5 14L9.5 14.2M6.5 14L7.1 16.8" stroke="#bae6fd" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/><circle cx="12" cy="12" r="1.3" fill="#fff"/></svg></div>`;
        } else {
          iconHtml = `<div class="tab-favicon" style="color:var(--accent);font-weight:700">V</div>`;
        }

        chunks.push(`
          <div class="${classes}" data-tab-id="${esc(tab.id)}" draggable="true" role="tab" aria-selected="${isActive}" title="${esc(tab.title)}&#10;${esc(tab.url)}">
            ${grp ? `<span class="tab-group-bar grp-${esc(grp.color)}"></span>` : ''}
            ${iconHtml}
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
        el.addEventListener('click', (e) => {
          if (e.target.closest('.tab-close')) return;
          Api.activateTab(tid);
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

    const activeTopEl = $('tabStrip').querySelector('.tab-item.active');
    if (activeTopEl) activeTopEl.scrollIntoView({ behavior: 'smooth', block: 'nearest', inline: 'nearest' });

    knownTabIds = new Set(browserState.tabs.map((t) => t.id));
    hasRenderedTabsOnce = true;
  }

  function animateCloseTab(tid) {
    const els = document.querySelectorAll(`.tab-item[data-tab-id="${CSS.escape(tid)}"]`);
    if (els.length) {
      els.forEach((el) => el.classList.add('tab-closing'));
      setTimeout(() => Api.closeTab(tid), 125);
    } else {
      Api.closeTab(tid);
    }
  }

  function updateToolbarForActiveTab() {
    const tab = activeTab();
    if (!tab) return;

    $('backBtn').disabled = !tab.canGoBack;
    $('forwardBtn').disabled = !tab.canGoForward;

    if (document.activeElement !== $('omniboxInput')) {
      $('omniboxInput').value = tab.url === 'velo://newtab' ? '' : tab.url;
    }

    const secBtn = $('siteSecurityBtn');
    const secIcon = $('securityIcon');
    secBtn.classList.remove('secure', 'insecure', 'internal');
    if (isInternalUrl(tab.url)) {
      secBtn.classList.add('internal');
      secIcon.innerHTML = '&#9889;';
    } else if (tab.url.startsWith('https://')) {
      secBtn.classList.add('secure');
      secIcon.innerHTML = '&#128274;';
    } else {
      secBtn.classList.add('insecure');
      secIcon.innerHTML = '&#9888;';
    }

    $('reloadBtn').title = tab.isLoading ? 'Stop Loading' : 'Reload (Ctrl+R)';

    const pct = Math.round((tab.zoom || 1) * 100);
    $('zoomBadge').textContent = `${pct}%`;
    $('zoomBadge').classList.toggle('hidden', pct === 100 || isInternalUrl(tab.url));

    const isStarred = bookmarks.some((b) => b.url === tab.url);
    $('bookmarkStarBtn').classList.toggle('starred', isStarred);

    const blocked = tab.blockedCount || 0;
    $('shieldCount').textContent = blocked > 99 ? '99+' : String(blocked);
    $('shieldCount').classList.toggle('hidden', blocked === 0);

    const isCwsDetail =
      /^https?:\/\/(chromewebstore\.google\.com|chrome\.google\.com\/webstore)\/detail\//i.test(tab.url || '');
    const extBtn = $('installExtBtn');
    if (extBtn) extBtn.classList.toggle('hidden', !isCwsDetail);

    const switchedTab = lastActiveTabId !== tab.id;
    lastActiveTabId = tab.id;

    const stage = $('pageStage');
    if (isInternalUrl(tab.url)) {
      stage.classList.remove('external-active');
      const key = `${tab.id}::${tab.url}`;
      if (lastRenderedInternalKey !== key) {
        lastRenderedInternalKey = key;
        window.VeloPages.renderInternalPage(stage, tab.url, pageCtx());
      }
      if (switchedTab && tab.url === 'velo://newtab') {
        focusAddressBarForNewTab();
      }
    } else {
      lastRenderedInternalKey = '';
      stage.classList.add('external-active');
      stage.innerHTML = '';
    }
  }

  function focusAddressBarForNewTab() {
    const omni = $('omniboxInput');
    if (!omni) return;
    suppressNextOmniFocusDropdown = true;
    Api.focusChromeUi().catch(() => {});
    requestAnimationFrame(() => {
      omni.focus({ preventScroll: true });
      omni.select();
      setTimeout(() => {
        if (activeTab()?.url === 'velo://newtab' && document.activeElement !== omni) {
          suppressNextOmniFocusDropdown = true;
          omni.focus({ preventScroll: true });
          omni.select();
        }
      }, 60);
    });
  }

  function applyBrowserState(snap) {
    browserState = snap;
    renderTabs();
    updateToolbarForActiveTab();
    scheduleSyncInsets();
  }

  async function navigateActive(input) {
    const tab = activeTab();
    if (!tab) {
      await Api.createTab(input, false, true, null);
      return;
    }
    closeAllOverlays();
    $('omniboxInput').blur();
    await Api.navigateTab(tab.id, input);
  }

  async function refreshBookmarksBar() {
    bookmarks = await Api.getBookmarks().catch(() => []);
    const barItems = bookmarks.filter((b) => b.folder === 'Bookmarks Bar');
    const bar = $('bookmarksBar');
    bar.innerHTML = barItems
      .map(
        (b) => `
      <button class="bm-chip" data-url="${esc(b.url)}" title="${esc(b.title)}&#10;${esc(b.url)}">
        ${b.favicon ? `<img class="hide-on-err" src="${esc(b.favicon)}" alt="" />` : ''}
        <span>${esc(b.title)}</span>
      </button>`
      )
      .join('');
    bar.querySelectorAll('img.hide-on-err').forEach((img) => {
      img.addEventListener('error', () => { img.style.display = 'none'; });
    });
    bar.querySelectorAll('.bm-chip').forEach((btn) => {
      btn.addEventListener('click', () => navigateActive(btn.dataset.url));
      btn.addEventListener('auxclick', (e) => {
        if (e.button === 1) Api.createTab(btn.dataset.url, false, false, null);
      });
    });
    updateToolbarForActiveTab();
  }

  function omniIconHtml(s) {
    const kind = s.kind || 'search';
    if (kind === 'history') {
      return `<span class="omni-row-icon" title="History"><svg viewBox="0 0 20 20" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><circle cx="10" cy="10" r="6.8"/><path d="M10 6.2v4.1l2.7 1.6"/></svg></span>`;
    }
    if (kind === 'bookmark') {
      return `<span class="omni-row-icon" title="Bookmark" style="color:#f5b942"><svg viewBox="0 0 20 20" width="14" height="14" fill="currentColor"><path d="M10 2.8l2.2 4.5 5 .7-3.6 3.5.9 5-4.5-2.4-4.5 2.4.9-5L2.8 8l5-.7L10 2.8z"/></svg></span>`;
    }
    if (kind === 'tab') {
      return `<span class="omni-row-icon" title="Open tab"><svg viewBox="0 0 20 20" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"><rect x="3" y="4.5" width="14" height="11" rx="2"/><path d="M3 8h14"/></svg></span>`;
    }
    if (kind === 'bang') {
      return `<span class="omni-row-icon" title="Shortcut" style="color:var(--accent)"><svg viewBox="0 0 20 20" width="14" height="14" fill="currentColor"><path d="M11.2 2.2L4.5 11h4.6l-.8 6.8L15.5 9h-4.6l.3-6.8z"/></svg></span>`;
    }
    if (kind === 'internal') {
      return `<span class="omni-row-icon" style="color:var(--accent);font-weight:700;font-size:12px">V</span>`;
    }
    if (kind === 'url') {
      const h = hostOf(s.url);
      if (h && !String(s.url || '').startsWith('velo://')) {
        const fav = 'https:' + '//www.google.com/s2/favicons?domain=' + encodeURIComponent(h) + '&sz=32';
        return `<span class="omni-row-icon"><img class="hide-on-err" src="${esc(fav)}" alt="" /></span>`;
      }
      return `<span class="omni-row-icon"><svg viewBox="0 0 20 20" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.6"><circle cx="10" cy="10" r="6.8"/><path d="M3.4 10h13.2M10 3.2c2.1 2.2 2.1 11.4 0 13.6M10 3.2c-2.1 2.2-2.1 11.4 0 13.6"/></svg></span>`;
    }
    return `<span class="omni-row-icon" title="Search"><svg viewBox="0 0 20 20" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><circle cx="9" cy="9" r="5.5"/><path d="M13.2 13.2L17 17"/></svg></span>`;
  }

  function renderOmniboxDropdown() {
    const dd = $('omniboxDropdown');
    if (!omniSuggestions.length) {
      dd.classList.add('hidden');
      if (activeOverlay === 'omnibox') closeAllOverlays();
      return;
    }
    if (activeOverlay !== 'omnibox') openOverlay('omnibox');
    const rect = $('omniboxWrap').getBoundingClientRect();
    dd.style.top = `${Math.round(rect.bottom + 6)}px`;
    dd.style.left = `${Math.round(rect.left)}px`;
    dd.style.width = `${Math.round(Math.max(rect.width, 320))}px`;
    dd.style.maxHeight = `${Math.max(160, Math.min(300, Math.floor(window.innerHeight * 0.42)))}px`;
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
    scheduleSyncInsets();

    dd.querySelectorAll('img.hide-on-err').forEach((img) => {
      img.addEventListener('error', () => { img.style.display = 'none'; });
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
      <button class="menu-item" data-act="flow"><span>Velo Flow Sync</span><span class="menu-kbd">Ctrl+Shift+F</span></button>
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
        if (act === 'newtab') Api.createTab('velo://newtab', false, true, null);
        else if (act === 'incognito') Api.createTab('velo://newtab', true, true, null);
        else if (act === 'reopen') Api.reopenClosedTab();
        else if (act === 'gemini') toggleGeminiDrawer();
        else if (act === 'flow') toggleFlowDrawer();
        else if (act === 'history') Api.createTab('velo://history', false, true, null);
        else if (act === 'bookmarks') Api.createTab('velo://bookmarks', false, true, null);
        else if (act === 'downloads') Api.createTab('velo://downloads', false, true, null);
        else if (act === 'passwords') Api.createTab('velo://passwords', false, true, null);
        else if (act === 'extensions') Api.createTab('velo://extensions', false, true, null);
        else if (act === 'settings') Api.createTab('velo://settings', false, true, null);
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

  async function openShieldPopover() {
    if (activeOverlay === 'shield') {
      closeAllOverlays();
      return;
    }
    openOverlay('shield');
    shieldWhitelist = await Api.getShieldWhitelist().catch(() => []);
    const tab = activeTab();
    const host = tab ? hostOf(tab.url) : '';
    const isWl = host ? shieldWhitelist.includes(host) : false;

    const pop = $('shieldPopover');
    const sRect = $('shieldBtn').getBoundingClientRect();
    pop.style.top = `${Math.round(sRect.bottom + 6)}px`;
    pop.style.right = `${Math.max(10, Math.round(window.innerWidth - sRect.right))}px`;
    pop.innerHTML = `
      <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:10px">
        <strong>Velo Shield</strong>
        <label class="switch"><input id="popShieldMaster" type="checkbox" ${settings.shieldEnabled ? 'checked' : ''}/><span class="slider"></span></label>
      </div>
      <div style="font-size:12px;color:var(--text-muted);margin-bottom:12px">
        ${browserState.totalBlocked || 0} trackers & ads blocked this session${tab ? ` (${tab.blockedCount || 0} on this tab)` : ''}.
      </div>
      ${
        host
          ? `<div style="display:flex;justify-content:space-between;align-items:center;padding:8px 0;border-top:1px solid var(--border)">
              <div>
                <div style="font-weight:600;font-size:12.5px">${esc(host)}</div>
                <div style="font-size:11px;color:var(--text-muted)">${isWl ? 'Shield paused on this site' : 'Shield active on this site'}</div>
              </div>
              <button id="popToggleSite" class="ghost-btn small">${isWl ? 'Resume' : 'Pause'}</button>
            </div>`
          : ''
      }
      <div style="display:flex;justify-content:flex-end;margin-top:10px">
        <button id="popShieldSettings" class="ghost-btn small">Privacy Settings</button>
      </div>
    `;
    pop.classList.remove('hidden');
    scheduleSyncInsets();

    pop.querySelector('#popShieldMaster').onchange = async (e) => {
      await saveSettings({ ...settings, shieldEnabled: e.target.checked });
      toast(e.target.checked ? 'Velo Shield enabled' : 'Velo Shield paused');
    };
    const siteBtn = pop.querySelector('#popToggleSite');
    if (siteBtn) {
      siteBtn.onclick = async () => {
        shieldWhitelist = await Api.setShieldWhitelist(host, !isWl);
        toast(!isWl ? `Shield paused for ${host}` : `Shield resumed for ${host}`);
        if (tab) Api.reloadTab(tab.id);
        closeAllOverlays();
      };
    }
    pop.querySelector('#popShieldSettings').onclick = () => {
      closeAllOverlays();
      Api.createTab('velo://settings', false, true, null);
    };
  }

  function openTabContextMenu(tabId, x, y) {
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
      <button class="menu-item" data-tact="flow">Send Tab to Velo Flow</button>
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
          toast('Sent tab to Velo Flow');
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

    const liveClients = flowStatus?.connectedClients || 0;
    $('flowLiveDot').classList.toggle('hidden', !flowStatus?.running);
    $('flowClientsBadge').textContent =
      liveClients > 0 ? `${liveClients} live` : flowStatus?.running ? `LAN :${flowStatus.port}` : 'Off';

    if (flowPairVisible && flowStatus) {
      $('flowPairBox').innerHTML = `
        <div class="flow-qr-frame">${flowStatus.qrSvg}</div>
        <div class="pair-code-display">${esc(flowStatus.pairCode)}</div>
        <div style="font-size:11px;color:var(--text-muted);word-break:break-all">${esc(flowStatus.pairUrl)}</div>
        <div style="display:flex;gap:6px">
          <button id="drCopyPair" class="ghost-btn small">Copy Link</button>
          <button id="drRegenCode" class="ghost-btn small">New Code</button>
        </div>
      `;
      $('flowPairBox').querySelector('#drCopyPair').onclick = () => {
        navigator.clipboard?.writeText(flowStatus.pairUrl);
        toast('Pair URL copied');
      };
      $('flowPairBox').querySelector('#drRegenCode').onclick = async () => {
        await Api.regenerateFlowCode();
        refreshFlowUI();
      };
    }

    renderFlowCards($('flowItemsFeed'), flowItems);

    const tab = activeTab();
    if (tab && tab.url.startsWith('velo://flow')) {
      lastRenderedInternalKey = '';
      updateToolbarForActiveTab();
    }
  }

  function renderFlowCards(container, items) {
    if (!container) return;
    if (!items || !items.length) {
      container.innerHTML = `<div style="padding:36px 14px;text-align:center;color:var(--text-muted)">Your Velo Flow is empty.<br/>Drop notes, links, or files here to sync seamlessly with your phone or Chromebook.</div>`;
      return;
    }

    container.innerHTML = items
      .map((it) => {
        let body = '';
        if (it.kind === 'link' && /^https?:\/\//i.test(it.content || '')) {
          body = `<a class="flow-card-link" data-open-link="${esc(it.content)}">${esc(it.title || it.content)}</a>
                  <div style="font-size:11px;color:var(--text-muted);margin-top:2px">${esc(it.content)}</div>`;
        } else if (it.kind === 'image') {
          body = `<div>${esc(it.fileName || it.content)} <span class="pill-badge">${fmtSize(it.fileSize)}</span></div>
                  <img class="flow-img-preview" data-flow-img="${esc(it.id)}" alt="" />`;
        } else if (it.kind === 'file') {
          body = `<div><strong>${esc(it.fileName || it.content)}</strong> <span class="pill-badge">${fmtSize(it.fileSize)}</span></div>`;
        } else {
          body = esc(it.content);
        }

        return `
          <div class="flow-card ${it.pinned ? 'pinned' : ''}">
            <div class="flow-card-meta">
              <span>${esc(it.senderName)} ${it.pinned ? '• Pinned' : ''}</span>
              <span>${fmtTime(it.createdAt)}</span>
            </div>
            <div class="flow-card-body">${body}</div>
            <div class="flow-card-actions">
              ${it.kind === 'link' ? `<button class="ghost-btn small fl-open" data-url="${esc(it.content)}">Open Tab</button>` : ''}
              ${it.kind === 'note' || it.kind === 'link' ? `<button class="ghost-btn small fl-copy" data-txt="${esc(it.content)}">Copy</button>` : ''}
              ${it.filePath ? `<button class="ghost-btn small fl-openfile" data-path="${esc(it.filePath)}">Open</button>` : ''}
              ${it.filePath ? `<button class="ghost-btn small fl-revealfile" data-path="${esc(it.filePath)}">Folder</button>` : ''}
              <button class="ghost-btn small fl-pin" data-id="${esc(it.id)}">${it.pinned ? 'Unpin' : 'Pin'}</button>
              <button class="ghost-btn small danger fl-del" data-id="${esc(it.id)}">Delete</button>
            </div>
          </div>
        `;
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
    container.querySelectorAll('.fl-openfile').forEach((el) => {
      el.onclick = () => Api.openPath(el.dataset.path, false);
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
      try {
        const dataUrl = await Api.getFlowFileDataUrl(img.dataset.flowImg);
        img.src = dataUrl;
      } catch (_) {}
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
      <div class="flow-card">
        <div class="flow-card-meta">
          <span>${esc(d.status)}</span>
          <span>${fmtTime(d.startedAt)}</span>
        </div>
        <div class="flow-card-body">
          <strong>${esc(d.filename)}</strong>
          <div style="font-size:11px;color:var(--text-muted);margin-top:2px">${fmtSize(d.sizeBytes)}</div>
        </div>
        ${
          d.status === 'blocked (malware)'
            ? `<div style="font-size:11px;color:var(--danger)">${esc(d.path)}</div>`
            : `<div class="flow-card-actions">
                 <button class="ghost-btn small dld-open" data-path="${esc(d.path)}">Open</button>
                 <button class="ghost-btn small dld-reveal" data-path="${esc(d.path)}">Folder</button>
               </div>`
        }
      </div>`
      )
      .join('');
    feed.querySelectorAll('.dld-open').forEach((b) => {
      b.onclick = () => Api.openPath(b.dataset.path, false).catch((e) => toast(String(e)));
    });
    feed.querySelectorAll('.dld-reveal').forEach((b) => {
      b.onclick = () => Api.openPath(b.dataset.path, true).catch((e) => toast(String(e)));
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
      await renderDownloadsDrawer();
    }
  }

  async function toggleGeminiDrawer(forceState = null) {
    const next = forceState !== null ? forceState : !geminiDrawerOpen;
    if (next) closeSideDrawersExcept('gemini');
    geminiDrawerOpen = next;
    $('geminiDrawer').classList.toggle('hidden', !geminiDrawerOpen);
    $('geminiBtn').classList.toggle('active', geminiDrawerOpen);
    scheduleSyncInsets();
    if (geminiDrawerOpen) {
      try {
        await Api.ensureGeminiPanel();
        scheduleSyncInsets();
      } catch (e) {
        toast(`Could not open Gemini panel: ${e}`);
      }
    }
  }

  function wireControls() {
    $('overlayBackdrop').addEventListener('click', closeAllOverlays);

    $('titlebarDrag').addEventListener('mousedown', (e) => {
      if (e.button === 0 && e.detail === 1) Api.windowStartDrag();
    });
    $('titlebarDrag').addEventListener('dblclick', () => Api.windowToggleMaximize());
    $('winMinBtn').onclick = () => Api.windowMinimize();
    $('winMaxBtn').onclick = () => Api.windowToggleMaximize();
    $('winCloseBtn').onclick = () => Api.windowClose();

    $('brandBtn').onclick = () => Api.createTab('velo://newtab', false, true, null);
    $('newTabBtn').onclick = () => Api.createTab('velo://newtab', false, true, null);
    $('vNewTabBtn').onclick = () => Api.createTab('velo://newtab', false, true, null);
    $('vIncognitoBtn').onclick = () => Api.createTab('velo://newtab', true, true, null);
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
    $('reloadBtn').onclick = () => {
      const t = activeTab();
      if (!t) return;
      if (t.isLoading) Api.stopTab(t.id);
      else Api.reloadTab(t.id);
    };
    $('homeBtn').onclick = () => navigateActive(settings?.homepageUrl || 'velo://newtab');

    const omni = $('omniboxInput');
    omni.addEventListener('focus', () => {
      omni.select();
      if (suppressNextOmniFocusDropdown) {
        suppressNextOmniFocusDropdown = false;
        return;
      }
      fetchSuggestions(omni.value);
    });
    omni.addEventListener('mousedown', () => {
      suppressNextOmniFocusDropdown = false;
      if (document.activeElement === omni && activeOverlay !== 'omnibox') {
        fetchSuggestions(omni.value);
      }
    });
    omni.addEventListener('input', () => {
      clearTimeout(omniDebounce);
      omniDebounce = setTimeout(() => fetchSuggestions(omni.value), 90);
    });
    omni.addEventListener('keydown', (e) => {
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        if (omniSuggestions.length) {
          omniSelectedIdx = (omniSelectedIdx + 1) % omniSuggestions.length;
          renderOmniboxDropdown();
        }
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        if (omniSuggestions.length) {
          omniSelectedIdx = (omniSelectedIdx - 1 + omniSuggestions.length) % omniSuggestions.length;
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
        closeAllOverlays();
        omni.blur();
        updateToolbarForActiveTab();
      }
    });

    async function fetchSuggestions(q) {
      try {
        omniSuggestions = await Api.getOmniboxSuggestions(q, true);
        omniSelectedIdx = -1;
        renderOmniboxDropdown();
      } catch (_) {}
    }

    $('siteSecurityBtn').onclick = openShieldPopover;
    $('shieldBtn').onclick = openShieldPopover;
    $('zoomBadge').onclick = () => {
      const t = activeTab();
      if (t) Api.setTabZoom(t.id, 1.0);
    };

    $('bookmarkStarBtn').onclick = async () => {
      const t = activeTab();
      if (!t || t.url === 'velo://newtab') return;
      const existing = bookmarks.find((b) => b.url === t.url);
      if (existing) {
        await Api.deleteBookmarkByUrl(t.url);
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
      toast('Active tab sent to Velo Flow');
      if (!flowDrawerOpen) toggleFlowDrawer(true);
    };

    $('geminiBtn').onclick = () => toggleGeminiDrawer();
    $('flowBtn').onclick = () => toggleFlowDrawer();
    $('downloadsBtn').onclick = () => toggleDownloadsDrawer();
    $('menuBtn').onclick = openChromeMenu;

    $('dlDrawerCloseBtn').onclick = () => toggleDownloadsDrawer(false);
    $('dlDrawerOpenDirBtn').onclick = () => Api.openPath(settings.downloadDir, false);
    $('dlDrawerFullBtn').onclick = () => {
      toggleDownloadsDrawer(false);
      Api.createTab('velo://downloads', false, true, null);
    };

    $('geminiCloseBtn').onclick = () => toggleGeminiDrawer(false);
    $('geminiReloadBtn').onclick = () => Api.reloadGeminiPanel();
    $('geminiOpenTabBtn').onclick = () => {
      toggleGeminiDrawer(false);
      const gmUrl = 'https:' + '//gemini.google.com/app';
      Api.createTab(gmUrl, false, true, null);
    };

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
        btn.textContent = '+ Install in Velo';
      }
    };

    // Clicking inside the webpage webview blurs chrome -> dismiss floating dropdown/menus cleanly
    window.addEventListener('blur', () => {
      if (activeOverlay === 'omnibox' || activeOverlay === 'menu' || activeOverlay === 'shield') {
        closeAllOverlays();
      }
    });

    if (typeof ResizeObserver !== 'undefined') {
      const ro = new ResizeObserver(() => scheduleSyncInsets());
      ro.observe($('topChrome'));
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
      Api.createTab('velo://flow', false, true, null);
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
    $('flowFileInput').onchange = async (e) => {
      for (const f of e.target.files || []) {
        const b64 = await fileToBase64(f);
        await Api.sendFlowFileBase64(f.name, b64);
      }
      e.target.value = '';
    };

    $('flowDrawer').addEventListener('dragover', (e) => e.preventDefault());
    $('flowDrawer').addEventListener('drop', async (e) => {
      e.preventDefault();
      for (const f of e.dataTransfer?.files || []) {
        const b64 = await fileToBase64(f);
        await Api.sendFlowFileBase64(f.name, b64);
      }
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
        if (cur) Api.reloadTab(cur.id);
      } else if (e.key === 'Escape') {
        if (activeOverlay) closeAllOverlays();
        else if (findBarOpen) toggleFindBar(false);
      } else if (mod && !e.shiftKey && key === 't') {
        e.preventDefault();
        Api.createTab('velo://newtab', false, true, null);
      } else if (mod && e.shiftKey && key === 'n') {
        e.preventDefault();
        Api.createTab('velo://newtab', true, true, null);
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
        toggleFlowDrawer();
      } else if (mod && e.shiftKey && key === 'b') {
        e.preventDefault();
        const nextLayout = settings.tabLayout === 'vertical' ? 'top' : 'vertical';
        await saveSettings({ ...settings, tabLayout: nextLayout });
      } else if (mod && !e.shiftKey && key === 'd') {
        e.preventDefault();
        $('bookmarkStarBtn').click();
      } else if (mod && !e.shiftKey && key === 'h') {
        e.preventDefault();
        Api.createTab('velo://history', false, true, null);
      } else if (mod && !e.shiftKey && key === 'j') {
        e.preventDefault();
        Api.createTab('velo://downloads', false, true, null);
      } else if (mod && e.shiftKey && key === 'o') {
        e.preventDefault();
        Api.createTab('velo://bookmarks', false, true, null);
      } else if (mod && key === ',') {
        e.preventDefault();
        Api.createTab('velo://settings', false, true, null);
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
    await Api.listen('downloads:updated', (ev) => {
      const d = ev.payload;
      if (d && d.status === 'blocked (malware)') {
        toast(`Blocked dangerous download: ${d.filename}`);
      } else if (d && d.status === 'completed' && settings?.autoOpenDownloadsPanel) {
        toast(`Downloaded: ${d.filename}`);
      }
      if (downloadsDrawerOpen) renderDownloadsDrawer();
      const tab = activeTab();
      if (tab && tab.url.startsWith('velo://downloads')) {
        lastRenderedInternalKey = '';
        updateToolbarForActiveTab();
      }
    });

    const [loadedSettings, initialState] = await Promise.all([
      Api.getSettings(),
      Api.getBrowserState(),
    ]);
    applySettings(loadedSettings);
    await refreshBookmarksBar();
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
    console.error('Velo init error:', err);
  });
})();

(function () {
  const { esc, fmtSize, fmtTime, fileToBase64 } = window.LumaApi;
  let activeSettingsTab = 'general';
  let ntpClockTimer = null;

  let defaultBrowserFocusHandler = null;
  let pageLifetime = null;
  function disposeInternalPage() {
    pageLifetime?.abort();
    pageLifetime = null;
    settingsRenderSeq++;
    closeCustomSelects();
    if (ntpClockTimer) {
      clearInterval(ntpClockTimer);
      ntpClockTimer = null;
    }
    if (defaultBrowserFocusHandler) {
      window.removeEventListener('focus', defaultBrowserFocusHandler);
      defaultBrowserFocusHandler = null;
    }
  }

  let activeCustomSelect = null;
  function closeCustomSelects() {
    if (activeCustomSelect) {
      activeCustomSelect.classList.remove('open');
      activeCustomSelect = null;
    }
  }
  document.addEventListener('click', (e) => {
    if (activeCustomSelect && !activeCustomSelect.contains(e.target)) {
      closeCustomSelects();
    }
  });
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') closeCustomSelects();
  });

  function upgradeSelects(root) {
    if (!root) return;
    root.querySelectorAll('select.select-input').forEach((sel) => {
      if (sel.dataset.lumaUpgraded === '1') return;
      sel.dataset.lumaUpgraded = '1';

      const wrap = document.createElement('div');
      wrap.className = 'luma-select';
      if (sel.style.width) wrap.style.width = sel.style.width;
      sel.parentNode.insertBefore(wrap, sel);
      wrap.appendChild(sel);
      sel.classList.add('luma-select-native');

      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'luma-select-trigger';
      const labelSpan = document.createElement('span');
      labelSpan.className = 'luma-select-label';
      const chevSpan = document.createElement('span');
      chevSpan.className = 'luma-select-chev';
      chevSpan.innerHTML = `<svg viewBox="0 -960 960 960" width="18" height="18" fill="currentColor"><path d="M469-358q-5-2-10-7L261-563q-9-9-8.5-21.5T262-606q9-9 21.5-9t21.5 9l175 176 176-176q9-9 21-8.5t21 9.5q9 9 9 21.5t-9 21.5L501-365q-5 5-10 7t-11 2q-6 0-11-2Z"/></svg>`;
      btn.appendChild(labelSpan);
      btn.appendChild(chevSpan);

      const menu = document.createElement('div');
      menu.className = 'luma-select-menu';
      menu.setAttribute('role', 'listbox');

      const syncUI = () => {
        const opts = Array.from(sel.options);
        const cur = opts[sel.selectedIndex] || opts[0];
        labelSpan.textContent = cur ? cur.textContent : '';
        menu.innerHTML = opts
          .map(
            (o, idx) => `
          <button type="button" class="luma-select-opt ${o.selected ? 'selected' : ''}" data-opt-idx="${idx}" role="option" aria-selected="${o.selected ? 'true' : 'false'}">
            <span class="luma-select-opt-txt">${esc(o.textContent)}</span>
            <span class="luma-select-chk">${o.selected ? `<svg viewBox="0 -960 960 960" width="16" height="16" fill="currentColor"><path d="m378-332 363-363q9-9 21.5-9t21.5 9q9 9 9 21.5t-9 21.5L399-267q-9 9-21 9t-21-9L175-449q-9-9-8.5-21.5T176-492q9-9 21.5-9t21.5 9l159 160Z"/></svg>` : ''}</span>
          </button>`
          )
          .join('');
        menu.querySelectorAll('.luma-select-opt').forEach((optBtn) => {
          optBtn.addEventListener('click', (e) => {
            e.stopPropagation();
            const idx = parseInt(optBtn.dataset.optIdx, 10);
            if (!Number.isNaN(idx) && sel.selectedIndex !== idx) {
              sel.selectedIndex = idx;
              sel.dispatchEvent(new Event('change', { bubbles: true }));
            }
            syncUI();
            closeCustomSelects();
          });
        });
      };

      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        const willOpen = !wrap.classList.contains('open');
        closeCustomSelects();
        if (willOpen) {
          syncUI();
          // Flip upward if near bottom of viewport
          const r = btn.getBoundingClientRect();
          wrap.classList.toggle('drop-up', window.innerHeight - r.bottom < 220 && r.top > 240);
          wrap.classList.add('open');
          activeCustomSelect = wrap;
        }
      });

      wrap.appendChild(btn);
      wrap.appendChild(menu);
      syncUI();
    });
  }


  async function copyText(ctx, value, message, key) {
    try {
      await navigator.clipboard.writeText(value);
    } catch {
      ctx.toast('Could not copy to the clipboard');
      return false;
    }
    ctx.toast(message, key);
    return true;
  }

  async function renderInternalPage(host, route, ctx) {
    disposeInternalPage();
    pageLifetime = new AbortController();
    // Keep late IPC responses confined to the page that requested them.
    const stage = document.createElement('div');
    stage.className = 'internal-page';
    host.replaceChildren(stage);
    host.scrollTop = 0;
    const baseRaw = String(route || 'luma://newtab').split('?')[0].replace(/\/$/, '');
    const base = baseRaw.toLowerCase();
    let out;
    if (base === 'luma://settings' || base.startsWith('luma://settings/')) {
      const sub = base.startsWith('luma://settings/') ? base.slice('luma://settings/'.length) : '';
      const subMap = {
        defaultbrowser: 'defaultBrowser',
        default: 'defaultBrowser',
        general: 'general',
        startup: 'general',
        onstartup: 'general',
        search: 'search',
        searchengines: 'search',
        appearance: 'appearance',
        theme: 'appearance',
        privacy: 'privacy',
        security: 'privacy',
        shield: 'privacy',
        performance: 'performance',
        memory: 'performance',
        downloads: 'downloads',
        import: 'import',
        importdata: 'import',
        flow: 'flow',
        shortcuts: 'shortcuts',
        about: 'shortcuts',
        help: 'shortcuts',
      };
      if (sub && subMap[sub]) {
        activeSettingsTab = subMap[sub];
      }
      out = await renderSettings(stage, ctx);
    } else switch (base) {
      case 'luma://newtab':
        out = await renderNewTab(stage, ctx);
        break;
      case 'luma://history':
        out = await renderHistory(stage, ctx);
        break;
      case 'luma://bookmarks':
        out = await renderBookmarks(stage, ctx);
        break;
      case 'luma://downloads':
        out = await renderDownloads(stage, ctx);
        break;
      case 'luma://extensions':
        out = await renderExtensions(stage, ctx);
        break;
      case 'luma://passwords':
        out = await renderPasswords(stage, ctx);
        break;
      case 'luma://blocked':
        out = await renderBlockedPage(stage, route, ctx);
        break;
      case 'luma://flow':
        out = await renderFlowPage(stage, ctx);
        break;
      default:
        out = await renderNewTab(stage, ctx);
        break;
    }
    upgradeSelects(stage);
    return out;
  }

  let cachedNtpFlowCount = 0;

  async function renderNewTab(stage, ctx) {
    if (!stage.isConnected) return;
    clearInterval(ntpClockTimer);
    ntpClockTimer = null;
    const s = ctx.settings;
    const prompt = window.LumaApi.searchPrompt(s);
    const bgClass =
      s.ntpBackground === 'aurora'
        ? 'ntp-bg-aurora'
        : s.ntpBackground === 'mesh'
          ? 'ntp-bg-mesh'
          : '';

    stage.innerHTML = `
      <div class="ntp-wrap ${bgClass}">
        ${
          s.ntpShowClock
            ? `<div class="ntp-clock" id="ntpClock">--:--</div>
               <div class="ntp-date" id="ntpDate"></div>`
            : `<h1 style="margin:8px 0 0;font-size:32px;letter-spacing:-0.02em">Luma</h1>`
        }

        <form class="ntp-search-box" id="ntpSearchForm">
          <span class="ntp-search-icon"><svg viewBox="0 -960 960 960" width="20" height="20" fill="currentColor"><path d="M378-329q-108.16 0-183.08-75Q120-479 120-585t75-181q75-75 181.5-75t181 75Q632-691 632-584.85 632-542 618-502q-14 40-42 75l242 240q9 8.56 9 21.78T818-143q-9 9-22.22 9-13.22 0-21.78-9L533-384q-30 26-69.96 40.5Q423.08-329 378-329Zm-1-60q81.25 0 138.13-57.5Q572-504 572-585t-56.87-138.5Q458.25-781 377-781q-82.08 0-139.54 57.5Q180-666 180-585t57.46 138.5Q294.92-389 377-389Z"/></svg></span>
          <input id="ntpSearchInput" type="text" aria-label="${esc(prompt)}" placeholder="${esc(prompt)}" autocomplete="off" />
          <button type="submit" class="ntp-go-btn" title="Search"><svg viewBox="0 -960 960 960" width="18" height="18" fill="currentColor"><path d="M686-450H190q-13 0-21.5-8.5T160-480q0-13 8.5-21.5T190-510h496L459-737q-9-9-9-21t9-21q9-9 21-9t21 9l278 278q5 5 7 10t2 11q0 6-2 11t-7 10L501-181q-9 9-21 9t-21-9q-9-9-9-21t9-21l227-227Z"/></svg></button>
        </form>

        ${
          s.ntpShowShortcuts
            ? `<div class="ntp-shortcuts" id="ntpShortcuts">
                ${(s.ntpShortcuts || [])
                  .map((sc, idx) => {
                    const urlStr = String(sc.url || '');
                    const isFlow = urlStr.startsWith('luma://flow');
                    const isInternal = urlStr.startsWith('luma://');
                    const host = isInternal ? '' : (ctx.normalizeFavHost ? ctx.normalizeFavHost(urlStr) : window.LumaApi.hostOf(urlStr));
                    const letter = esc((sc.title || 'L').slice(0, 1).toUpperCase());
                    const cachedFav = host && ctx.getCachedFavicon ? ctx.getCachedFavicon(host) : '';
                    const avatarHtml = isFlow
                      ? `<div class="shortcut-avatar">
                           <svg viewBox="0 -960 960 960" width="24" height="24" fill="currentColor" shape-rendering="geometricPrecision"><path d="M220-477q0 63 23.5 109.5T307-287l30 21v-94q0-13 8.5-21.5T367-390q13 0 21.5 8.5T397-360v170q0 13-8.5 21.5T367-160H197q-13 0-21.5-8.5T167-190q0-13 8.5-21.5T197-220h100l-15-12q-64-51-93-111t-29-134q0-94 49.5-171.5T342-766q11-5 21 0t14 16q5 11 0 22.5T361-710q-64 34-102.5 96.5T220-477Zm520-6q0-48-23.5-97.5T655-668l-29-26v94q0 13-8.5 21.5T596-570q-13 0-21.5-8.5T566-600v-170q0-13 8.5-21.5T596-800h170q13 0 21.5 8.5T796-770q0 13-8.5 21.5T766-740H665l15 14q60 56 90 120t30 123q0 93-48 169.5T623-195q-11 6-22.5 1.5T584-210q-5-11 0-22.5t16-17.5q65-33 102.5-96T740-483Z"/></svg>
                         </div>`
                      : isInternal
                        ? `<div class="shortcut-avatar">
                             <img src="assets/luma.svg" alt="" width="32" height="32" />
                           </div>`
                        : host
                          ? `<div class="shortcut-avatar">
                               <img class="shortcut-logo" data-fav-host="${esc(host)}" decoding="sync" loading="eager" ${cachedFav ? `src="${esc(cachedFav)}"` : 'style="display:none"'} data-fallback-bg="${esc(sc.color || '#3b82f6')}" alt="" />
                               <span class="shortcut-fallback" style="display:${cachedFav ? 'none' : 'flex'};background:${esc(sc.color || '#3b82f6')}">${letter}</span>
                             </div>`
                          : `<div class="shortcut-avatar"><span class="shortcut-fallback" style="display:flex;background:${esc(sc.color || '#4f8cff')}">${letter}</span></div>`;
                    return `
                  <div class="shortcut-tile" data-sc-idx="${idx}" data-url="${esc(sc.url)}" title="${esc(sc.title)}&#10;${esc(sc.url)}">
                    <button type="button" class="shortcut-open">
                    ${avatarHtml}
                    <span class="shortcut-label">${esc(sc.title)}</span>
                    </button>
                    <button class="shortcut-more-btn" data-sc-menu="${idx}" aria-label="Options for ${esc(sc.title)}" title="Shortcut options">&#8942;</button>
                  </div>`;
                  })
                  .join('')}
                <button type="button" class="shortcut-tile" id="ntpAddShortcut">
                  <span class="shortcut-avatar shortcut-add-avatar" aria-hidden="true">+</span>
                  <span class="shortcut-label">Add shortcut</span>
                </button>
              </div>`
            : ''
        }

      </div>
    `;

    const updateClock = () => {
      const c = stage.querySelector('#ntpClock');
      const d = stage.querySelector('#ntpDate');
      if (!c) return;
      const now = new Date();
      c.textContent = now.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
      if (d) {
        d.textContent = now.toLocaleDateString([], {
          weekday: 'long',
          month: 'long',
          day: 'numeric',
        });
      }
    };
    if (s.ntpShowClock) {
      updateClock();
      ntpClockTimer = setInterval(updateClock, 10000);
    }

    if (s.ntpShowShortcuts && ctx.primeFavicons) {
      const uncached = (s.ntpShortcuts || [])
        .map((sc) => sc.url)
        .filter((u) => {
          const h = ctx.normalizeFavHost ? ctx.normalizeFavHost(u) : '';
          return h && !(ctx.getCachedFavicon && ctx.getCachedFavicon(h));
        });
      if (uncached.length) ctx.primeFavicons(uncached);
    }

    stage.querySelector('#ntpSearchForm').addEventListener('submit', (e) => {
      e.preventDefault();
      const q = stage.querySelector('#ntpSearchInput').value.trim();
      if (q) ctx.navigateActive(q);
    });

    const openShortcutMenu = (idx, x, y) => {
      const list = [...(ctx.settings.ntpShortcuts || [])];
      const sc = list[idx];
      if (!sc) return;

      const menuItems = [
        {
          label: 'Open in New Tab',
          onClick: () => ctx.createTab(sc.url, false),
        },
        {
          label: 'Open in Incognito Tab',
          onClick: () => ctx.createTab(sc.url, true),
        },
        { sep: true },
        {
          label: 'Rename Shortcut...',
          onClick: () => {
            ctx.openModal({
              title: 'Rename Shortcut',
              bodyHtml: `<input id="mScRename" class="text-input" value="${esc(sc.title)}" placeholder="Shortcut name" />`,
              onSave: async (dlg) => {
                const title = dlg.querySelector('#mScRename').value.trim();
                if (!title) return 'Enter a shortcut name.';
                const updated = [...(ctx.settings.ntpShortcuts || [])];
                if (updated[idx]) {
                  updated[idx] = { ...updated[idx], title };
                  await ctx.saveSettings({ ...ctx.settings, ntpShortcuts: updated });
                  renderNewTab(stage, ctx);
                  ctx.toast('Shortcut renamed');
                }
              },
            });
          },
        },
        {
          label: 'Edit Shortcut...',
          onClick: () => {
            ctx.openModal({
              title: 'Edit Shortcut',
              bodyHtml: `
                <input id="mScTitle" class="text-input" value="${esc(sc.title)}" placeholder="Site name" />
                <input id="mScUrl" class="text-input" value="${esc(sc.url)}" placeholder="URL (e.g. youtube.com)" />
                <input id="mScColor" class="text-input" type="color" value="${esc(sc.color || '#4f8cff')}" style="height:36px;padding:2px" />
              `,
              onSave: async (dlg) => {
                const title = dlg.querySelector('#mScTitle').value.trim();
                let url = dlg.querySelector('#mScUrl').value.trim();
                const color = dlg.querySelector('#mScColor').value || '#4f8cff';
                if (!title || !url) return 'Enter a shortcut name and URL.';
                if (!/^([a-z]+:)?\/\//i.test(url) && !url.startsWith('luma://')) {
                  url = 'https://' + url;
                }
                const updated = [...(ctx.settings.ntpShortcuts || [])];
                if (updated[idx]) {
                  updated[idx] = { ...updated[idx], title, url, color };
                  await ctx.saveSettings({ ...ctx.settings, ntpShortcuts: updated });
                  renderNewTab(stage, ctx);
                  ctx.toast('Shortcut updated');
                }
              },
            });
          },
        },
      ];

      if (idx > 0) {
        menuItems.push({
          label: 'Move Left',
          onClick: async () => {
            const updated = [...(ctx.settings.ntpShortcuts || [])];
            [updated[idx - 1], updated[idx]] = [updated[idx], updated[idx - 1]];
            await ctx.saveSettings({ ...ctx.settings, ntpShortcuts: updated });
            renderNewTab(stage, ctx);
          },
        });
      }
      if (idx < list.length - 1) {
        menuItems.push({
          label: 'Move Right',
          onClick: async () => {
            const updated = [...(ctx.settings.ntpShortcuts || [])];
            [updated[idx + 1], updated[idx]] = [updated[idx], updated[idx + 1]];
            await ctx.saveSettings({ ...ctx.settings, ntpShortcuts: updated });
            renderNewTab(stage, ctx);
          },
        });
      }

      menuItems.push(
        { sep: true },
        {
          label: 'Remove Shortcut',
          danger: true,
          onClick: async () => {
            const updated = [...(ctx.settings.ntpShortcuts || [])];
            updated.splice(idx, 1);
            await ctx.saveSettings({ ...ctx.settings, ntpShortcuts: updated });
            renderNewTab(stage, ctx);
            ctx.toast('Shortcut removed');
          },
        },
        {
          label: 'Remove All Shortcuts',
          danger: true,
          onClick: async () => {
            await ctx.saveSettings({ ...ctx.settings, ntpShortcuts: [] });
            renderNewTab(stage, ctx);
            ctx.toast('All shortcuts cleared');
          },
        },
        {
          label: 'Hide Shortcuts Row',
          onClick: async () => {
            await ctx.saveSettings({ ...ctx.settings, ntpShowShortcuts: false });
            renderNewTab(stage, ctx);
            ctx.toast('Shortcuts hidden (re-enable in Appearance settings)');
          },
        }
      );

      ctx.openContextMenu(x, y, menuItems);
    };

    let suppressShortcutClick = false;
    const scContainer = stage.querySelector('#ntpShortcuts');

    stage.querySelectorAll('.shortcut-tile[data-sc-idx]').forEach((tile) => {
      const idx = parseInt(tile.dataset.scIdx, 10);

      tile.addEventListener('pointerdown', (e) => {
        if (e.button !== 0 || e.target.closest('.shortcut-more-btn') || !scContainer) return;
        const startX = e.clientX;
        const startY = e.clientY;
        const rect = tile.getBoundingClientRect();
        const offX = startX - rect.left;
        const offY = startY - rect.top;
        let dragging = false;
        let ghost = null;

        const onMove = (ev) => {
          const dx = ev.clientX - startX;
          const dy = ev.clientY - startY;
          if (!dragging && Math.hypot(dx, dy) < 7) return;
          if (!dragging) {
            dragging = true;
            suppressShortcutClick = true;
            ghost = tile.cloneNode(true);
            ghost.classList.add('shortcut-drag-ghost');
            ghost.style.width = `${rect.width}px`;
            ghost.style.height = `${rect.height}px`;
            ghost.style.left = `${ev.clientX - offX}px`;
            ghost.style.top = `${ev.clientY - offY}px`;
            document.body.appendChild(ghost);
            tile.classList.add('shortcut-dragging');
          }
          ghost.style.left = `${ev.clientX - offX}px`;
          ghost.style.top = `${ev.clientY - offY}px`;

          const tiles = Array.from(scContainer.querySelectorAll('.shortcut-tile[data-sc-idx]'));
          for (const other of tiles) {
            if (other === tile) continue;
            const r = other.getBoundingClientRect();
            if (ev.clientX >= r.left && ev.clientX <= r.right && ev.clientY >= r.top && ev.clientY <= r.bottom) {
              const allNow = Array.from(scContainer.querySelectorAll('.shortcut-tile[data-sc-idx]'));
              const fromPos = allNow.indexOf(tile);
              const toPos = allNow.indexOf(other);
              if (fromPos !== -1 && toPos !== -1 && fromPos !== toPos) {
                if (fromPos < toPos) scContainer.insertBefore(tile, other.nextSibling);
                else scContainer.insertBefore(tile, other);
              }
              break;
            }
          }
        };

        const signal = pageLifetime.signal;
        const onUp = async (event) => {
          signal.removeEventListener('abort', onUp);
          window.removeEventListener('blur', onUp);
          window.removeEventListener('pointermove', onMove);
          window.removeEventListener('pointerup', onUp);
          window.removeEventListener('pointercancel', onUp);
          if (!dragging) return;
          if (ghost) ghost.remove();
          tile.classList.remove('shortcut-dragging');
          setTimeout(() => { suppressShortcutClick = false; }, 60);
          if (event.type !== 'pointerup') {
            if (!signal.aborted) renderNewTab(stage, ctx);
            return;
          }

          const orderedOrigIndices = Array.from(
            scContainer.querySelectorAll('.shortcut-tile[data-sc-idx]')
          ).map((el) => parseInt(el.dataset.scIdx, 10));
          const origList = [...(ctx.settings.ntpShortcuts || [])];
          const reordered = orderedOrigIndices
            .map((oi) => origList[oi])
            .filter(Boolean);
          const changed = orderedOrigIndices.some((oi, pos) => oi !== pos);
          if (changed && reordered.length === origList.length) {
            await ctx.saveSettings({ ...ctx.settings, ntpShortcuts: reordered });
            renderNewTab(stage, ctx);
          }
        };

        signal.addEventListener('abort', onUp);
        window.addEventListener('blur', onUp);
        window.addEventListener('pointermove', onMove);
        window.addEventListener('pointerup', onUp);
        window.addEventListener('pointercancel', onUp);
      });

      tile.addEventListener('click', (e) => {
        if (suppressShortcutClick || e.target.closest('.shortcut-more-btn')) return;
        ctx.navigateActive(tile.dataset.url);
      });
      tile.addEventListener('auxclick', (e) => {
        if (e.button === 1) {
          e.preventDefault();
          ctx.createTab(tile.dataset.url, false);
        }
      });
      tile.addEventListener('contextmenu', (e) => {
        e.preventDefault();
        openShortcutMenu(idx, e.clientX, e.clientY);
      });
    });

    stage.querySelectorAll('img.shortcut-logo').forEach((img) => {
      img.addEventListener('error', () => {
        img.style.display = 'none';
        if (img.parentElement) img.parentElement.style.background = img.dataset.fallbackBg || '#4f8cff';
        if (img.nextElementSibling) img.nextElementSibling.style.display = 'flex';
      });
    });

    stage.querySelectorAll('.shortcut-more-btn').forEach((btn) => {
      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        const rect = btn.getBoundingClientRect();
        openShortcutMenu(parseInt(btn.dataset.scMenu, 10), rect.left, rect.bottom + 4);
      });
    });

    const addBtn = stage.querySelector('#ntpAddShortcut');
    if (addBtn) {
      addBtn.addEventListener('click', () => {
        ctx.openModal({
          title: 'Add New Tab Shortcut',
          bodyHtml: `
            <input id="mScTitle" class="text-input" placeholder="Site name (e.g. Discord)" />
            <input id="mScUrl" class="text-input" placeholder="URL (e.g. discord.com)" />
            <input id="mScColor" class="text-input" type="color" value="#4f8cff" style="height:36px;padding:2px" />
          `,
          onSave: async (dlg) => {
            const title = dlg.querySelector('#mScTitle').value.trim();
            let url = dlg.querySelector('#mScUrl').value.trim();
            const color = dlg.querySelector('#mScColor').value || '#4f8cff';
            if (!title || !url) return 'Enter a shortcut name and URL.';
            if (!/^([a-z]+:)?\/\//i.test(url) && !url.startsWith('luma://')) {
              url = 'https://' + url;
            }
            const next = {
              ...ctx.settings,
              ntpShortcuts: [
                ...(ctx.settings.ntpShortcuts || []),
                { id: 'sc-' + Date.now(), title, url, color },
              ],
            };
            await ctx.saveSettings(next);
            renderNewTab(stage, ctx);
          },
        });
      });
    }

    const flowCard = stage.querySelector('#ntpFlowCard');
    if (flowCard) {
      flowCard.addEventListener('click', () => ctx.createTab('luma://flow', false));
      Promise.all([
        window.LumaApi.getFlowItems().catch(() => null),
        window.LumaApi.getFlowStatus().catch(() => null),
      ]).then(([items, status]) => {
        if (Array.isArray(items)) {
          cachedNtpFlowCount = items.length;
          const numEl = stage.querySelector('#ntpFlowCount');
          if (numEl) numEl.textContent = String(items.length);
        }
        if (status) {
          const subEl = stage.querySelector('#ntpFlowSub');
          if (subEl) subEl.textContent = status.cloudConnected ? 'Luma Flow • Cloud Live' : 'Luma Flow • Cloudflare Relay';
        }
      });
    }
  }

  const settingsMetaCache = {
    stats: null,
    flowStatus: null,
    sbStatus: null,
    defaultStatus: null,
  };
  let settingsRenderSeq = 0;

  async function renderSettings(stage, ctx, opts = {}) {
    const seq = ++settingsRenderSeq;
    const sections = [
      ['general', 'General', `<svg viewBox="0 -960 960 960" width="17" height="17" fill="currentColor"><path d="M435.5-128.63Q427-137.25 427-150v-165q0-12.75 8.68-21.38 8.67-8.62 21.5-8.62 12.82 0 21.32 8.62 8.5 8.63 8.5 21.38v53h323q12.75 0 21.38 8.68 8.62 8.67 8.62 21.5 0 12.82-8.62 21.32-8.63 8.5-21.38 8.5H487v52q0 12.75-8.68 21.37-8.67 8.63-21.5 8.63-12.82 0-21.32-8.63ZM150-202q-12.75 0-21.37-8.68-8.63-8.67-8.63-21.5 0-12.82 8.63-21.32 8.62-8.5 21.37-8.5h187q12.75 0 21.38 8.68 8.62 8.67 8.62 21.5 0 12.82-8.62 21.32-8.63 8.5-21.38 8.5H150Zm165.5-174.63Q307-385.25 307-398v-52H150q-12.75 0-21.37-8.68-8.63-8.67-8.63-21.5 0-12.82 8.63-21.32 8.62-8.5 21.37-8.5h157v-54q0-12.75 8.68-21.38 8.67-8.62 21.5-8.62 12.82 0 21.32 8.62 8.5 8.63 8.5 21.38v166q0 12.75-8.68 21.37-8.67 8.63-21.5 8.63-12.82 0-21.32-8.63ZM457-450q-12.75 0-21.37-8.68-8.63-8.67-8.63-21.5 0-12.82 8.63-21.32 8.62-8.5 21.37-8.5h353q12.75 0 21.38 8.68 8.62 8.67 8.62 21.5 0 12.82-8.62 21.32-8.63 8.5-21.38 8.5H457Zm144.5-173.63Q593-632.25 593-645v-165q0-12.75 8.68-21.38 8.67-8.62 21.5-8.62 12.82 0 21.32 8.62 8.5 8.63 8.5 21.38v52h157q12.75 0 21.38 8.68 8.62 8.67 8.62 21.5 0 12.82-8.62 21.32-8.63 8.5-21.38 8.5H653v53q0 12.75-8.68 21.37-8.67 8.63-21.5 8.63-12.82 0-21.32-8.63ZM150-698q-12.75 0-21.37-8.68-8.63-8.67-8.63-21.5 0-12.82 8.63-21.32 8.62-8.5 21.37-8.5h353q12.75 0 21.38 8.68 8.62 8.67 8.62 21.5 0 12.82-8.62 21.32-8.63 8.5-21.38 8.5H150Z"/></svg>`],
      ['defaultBrowser', 'Default browser', `<svg viewBox="0 -960 960 960" width="17" height="17" fill="currentColor"><path d="M324-111.5Q251-143 197-197t-85.5-127Q80-397 80-480t31.5-156Q143-709 197-763t127-85.5Q397-880 480-880t156 31.5Q709-817 763-763t85.5 127Q880-563 880-480t-31.5 156Q817-251 763-197t-127 85.5Q563-80 480-80t-156-31.5ZM437-141v-82q-35 0-59-26t-24-61v-44L149-559q-5 20-7 39.5t-2 39.5q0 130 84.5 227T437-141Zm294-108q44-48 66.5-107.5T820-480q0-106-58-192.5T607-799v18q0 35-24 61t-59 26h-87v87q0 17-13.5 28T393-568h-83v88h258q17 0 28 13t11 30v127h43q29 0 51 17t30 44Z"/></svg>`],
      ['search', 'Search Engines', `<svg viewBox="0 -960 960 960" width="17" height="17" fill="currentColor"><path d="M378-329q-108.16 0-183.08-75Q120-479 120-585t75-181q75-75 181.5-75t181 75Q632-691 632-584.85 632-542 618-502q-14 40-42 75l242 240q9 8.56 9 21.78T818-143q-9 9-22.22 9-13.22 0-21.78-9L533-384q-30 26-69.96 40.5Q423.08-329 378-329Zm-1-60q81.25 0 138.13-57.5Q572-504 572-585t-56.87-138.5Q458.25-781 377-781q-82.08 0-139.54 57.5Q180-666 180-585t57.46 138.5Q294.92-389 377-389Z"/></svg>`],
      ['appearance', 'Appearance', `<svg viewBox="0 -960 960 960" width="17" height="17" fill="currentColor"><path d="M480-80q-82 0-155-31.5t-127.5-86Q143-252 111.5-325T80-480q0-85 32-158t87.5-127q55.5-54 130-84.5T489-880q79 0 150 26.5T763.5-780q53.5 47 85 111.5T880-527q0 108-63 170.5T650-294h-75q-18 0-31 14t-13 31q0 27 14.5 46t14.5 44q0 38-21 58.5T480-80Zm0-400Zm-198 11q15-15 15-35t-15-35q-15-15-35-15t-35 15q-15 15-15 35t15 35q15 15 35 15t35-15Zm126-170q15-15 15-35t-15-35q-15-15-35-15t-35 15q-15 15-15 35t15 35q15 15 35 15t35-15Zm214 0q15-15 15-35t-15-35q-15-15-35-15t-35 15q-15 15-15 35t15 35q15 15 35 15t35-15Zm131 170q15-15 15-35t-15-35q-15-15-35-15t-35 15q-15 15-15 35t15 35q15 15 35 15t35-15ZM480-140q11 0 15.5-4.5T500-159q0-14-14.5-26T471-238q0-46 30-81t76-35h73q76 0 123-44.5T820-527q0-132-100-212.5T489-820q-146 0-247.5 98.5T140-480q0 141 99.5 240.5T480-140Z"/></svg>`],
      ['privacy', 'Privacy & Security', `<svg viewBox="0 -960 960 960" width="17" height="17" fill="currentColor"><path d="M470.12-85q-4.56-1-9.12-3-139-47-220-168.5t-81-266.61V-719q0-19.26 10.88-34.66Q181.75-769.07 199-776l260-97q11-4 21-4t21 4l260 97q17.25 6.93 28.13 22.34Q800-738.26 800-719v195.89Q800-378 719-256.5T499-88q-4.56 2-9.12 3T480-84q-5.32 0-9.88-1Zm9.88-58q115-38 187.5-143.5T740-523v-196l-260-98-260 98v196q0 131 72.5 236.5T480-143Zm0-337Z"/></svg>`],
      ['performance', 'Performance', `<svg viewBox="0 -960 960 960" width="17" height="17" fill="currentColor"><path d="M473.5-303.5Q517-305 537-336l179-280q7-11-1.5-19.5T695-637L418-456q-30 20-32 64t21 67q23 23 66.5 21.5ZM478-799q45 0 94.5 12t97.5 39q11 7 15 19.31 4 12.31-4 23.5t-20.5 12.69Q648-691 636-697q-41-22-83.5-32T478-739q-140.48 0-239.24 100.22Q140-538.57 140-396.02 140-351 152.5-305q12.5 46 35.5 85h579q22-36 35-84t13-94q0-35-9-75.5T776-551q-7-11-5.5-24t12.5-20q10.64-8 23.32-4T825-583q23 45 35.5 89.5T875-404q2 60-12 113t-41 98q-12 23-25.5 28t-33.5 5H192q-17 0-33.5-8.5T134-193q-26-48-40-97.5T80-396q0-83 31.5-156.5t85.5-128Q251-735 323.68-767T478-799Zm-9 331Z"/></svg>`],
      ['downloads', 'Downloads', `<svg viewBox="0 -960 960 960" width="17" height="17" fill="currentColor"><path d="M469-327q-5-2-10-7L308-485q-9-9.27-8.5-21.64.5-12.36 9.11-21.36 9.39-9 21.89-9t21.5 9l98 99v-341q0-12.75 8.68-21.38 8.67-8.62 21.5-8.62 12.82 0 21.32 8.62 8.5 8.63 8.5 21.38v341l99-99q8.8-9 20.9-8.5 12.1.5 21.49 9.5 8.61 9 8.61 21.5t-9 21.5L501-334q-5 5-10.13 7-5.14 2-11 2-5.87 0-10.87-2ZM220-160q-24 0-42-18t-18-42v-113q0-12.75 8.68-21.38 8.67-8.62 21.5-8.62 12.82 0 21.32 8.62 8.5 8.63 8.5 21.38v113h520v-113q0-12.75 8.68-21.38 8.67-8.62 21.5-8.62 12.82 0 21.32 8.62 8.5 8.63 8.5 21.38v113q0 24-18 42t-42 18H220Z"/></svg>`],
      ['import', 'Import Data', `<svg viewBox="0 -960 960 960" width="17" height="17" fill="currentColor"><path d="M220-160q-24 0-42-18t-18-42v-113q0-12.75 8.68-21.38 8.67-8.62 21.5-8.62 12.82 0 21.32 8.62 8.5 8.63 8.5 21.38v113h520v-113q0-12.75 8.68-21.38 8.67-8.62 21.5-8.62 12.82 0 21.32 8.62 8.5 8.63 8.5 21.38v113q0 24-18 42t-42 18H220Zm230-524-99 99q-8.8 9-20.9 8.5-12.1-.5-21.49-9.5-8.61-9-8.61-21.5t9-21.5l150-150q5-5 10.13-7 5.14-2 11-2 5.87 0 10.87 2 5 2 10 7l151 151q9 9 9 21t-8.61 21q-9.39 9-21.89 9t-21.5-9l-99-98v341q0 12.75-8.68 21.37-8.67 8.63-21.5 8.63-12.82 0-21.32-8.63-8.5-8.62-8.5-21.37v-341Z"/></svg>`],
      ['flow', 'Luma Flow', `<svg viewBox="0 -960 960 960" width="17" height="17" fill="currentColor"><path d="M220-477q0 63 23.5 109.5T307-287l30 21v-94q0-13 8.5-21.5T367-390q13 0 21.5 8.5T397-360v170q0 13-8.5 21.5T367-160H197q-13 0-21.5-8.5T167-190q0-13 8.5-21.5T197-220h100l-15-12q-64-51-93-111t-29-134q0-94 49.5-171.5T342-766q11-5 21 0t14 16q5 11 0 22.5T361-710q-64 34-102.5 96.5T220-477Zm520-6q0-48-23.5-97.5T655-668l-29-26v94q0 13-8.5 21.5T596-570q-13 0-21.5-8.5T566-600v-170q0-13 8.5-21.5T596-800h170q13 0 21.5 8.5T796-770q0 13-8.5 21.5T766-740H665l15 14q60 56 90 120t30 123q0 93-48 169.5T623-195q-11 6-22.5 1.5T584-210q-5-11 0-22.5t16-17.5q65-33 102.5-96T740-483Z"/></svg>`],
      ['shortcuts', 'Shortcuts & About', `<svg viewBox="0 -960 960 960" width="17" height="17" fill="currentColor"><path d="M140-200q-24 0-42-18.5T80-260v-440q0-24 18-42t42-18h680q24 0 42 18t18 42v440q0 23-18 41.5T820-200H140Zm0-60h680v-440H140v440Zm190-65h300q12.75 0 21.38-8.68 8.62-8.67 8.62-21.5 0-12.82-8.62-21.32-8.63-8.5-21.38-8.5H330q-12.75 0-21.37 8.68-8.63 8.67-8.63 21.5 0 12.82 8.63 21.32 8.62 8.5 21.37 8.5Zm-190 65v-440 440Zm114.5-323.68q8.5-8.67 8.5-21.5 0-12.82-8.68-21.32-8.67-8.5-21.5-8.5-12.82 0-21.32 8.68-8.5 8.67-8.5 21.5 0 12.82 8.68 21.32 8.67 8.5 21.5 8.5 12.82 0 21.32-8.68Zm124 0q8.5-8.67 8.5-21.5 0-12.82-8.68-21.32-8.67-8.5-21.5-8.5-12.82 0-21.32 8.68-8.5 8.67-8.5 21.5 0 12.82 8.68 21.32 8.67 8.5 21.5 8.5 12.82 0 21.32-8.68Zm123 0q8.5-8.67 8.5-21.5 0-12.82-8.68-21.32-8.67-8.5-21.5-8.5-12.82 0-21.32 8.68-8.5 8.67-8.5 21.5 0 12.82 8.68 21.32 8.67 8.5 21.5 8.5 12.82 0 21.32-8.68Zm124 0q8.5-8.67 8.5-21.5 0-12.82-8.68-21.32-8.67-8.5-21.5-8.5-12.82 0-21.32 8.68-8.5 8.67-8.5 21.5 0 12.82 8.68 21.32 8.67 8.5 21.5 8.5 12.82 0 21.32-8.68Zm123 0q8.5-8.67 8.5-21.5 0-12.82-8.68-21.32-8.67-8.5-21.5-8.5-12.82 0-21.32 8.68-8.5 8.67-8.5 21.5 0 12.82 8.68 21.32 8.67 8.5 21.5 8.5 12.82 0 21.32-8.68Zm-494 125q8.5-8.67 8.5-21.5 0-12.82-8.68-21.32-8.67-8.5-21.5-8.5-12.82 0-21.32 8.68-8.5 8.67-8.5 21.5 0 12.82 8.68 21.32 8.67 8.5 21.5 8.5 12.82 0 21.32-8.68Zm124 0q8.5-8.67 8.5-21.5 0-12.82-8.68-21.32-8.67-8.5-21.5-8.5-12.82 0-21.32 8.68-8.5 8.67-8.5 21.5 0 12.82 8.68 21.32 8.67 8.5 21.5 8.5 12.82 0 21.32-8.68Zm123 0q8.5-8.67 8.5-21.5 0-12.82-8.68-21.32-8.67-8.5-21.5-8.5-12.82 0-21.32 8.68-8.5 8.67-8.5 21.5 0 12.82 8.68 21.32 8.67 8.5 21.5 8.5 12.82 0 21.32-8.68Zm124 0q8.5-8.67 8.5-21.5 0-12.82-8.68-21.32-8.67-8.5-21.5-8.5-12.82 0-21.32 8.68-8.5 8.67-8.5 21.5 0 12.82 8.68 21.32 8.67 8.5 21.5 8.5 12.82 0 21.32-8.68Zm123 0q8.5-8.67 8.5-21.5 0-12.82-8.68-21.32-8.67-8.5-21.5-8.5-12.82 0-21.32 8.68-8.5 8.67-8.5 21.5 0 12.82 8.68 21.32 8.67 8.5 21.5 8.5 12.82 0 21.32-8.68Z"/></svg>`],
    ];

    const sectionKeywords = {
      general: 'general startup restore new tab homepage home button omnibox suggestions url default browser',
      defaultBrowser: 'default browser make default windows apps http https html links system browser',
      search: 'search engine google duckduckgo bing brave youtube github bangs shortcuts',
      appearance: 'appearance theme luma night day graphite dark light midnight nord slate accent color tabs vertical bookmarks bar compact density zoom new tab clock shortcuts aurora mesh',
      privacy: 'privacy security safe browsing malware phishing https user agent clear browsing data history downloads',
      performance: 'performance memory saver sleep tabs ram idle webviews hardware',
      downloads: 'downloads folder path auto open panel files',
      import: 'import chrome bookmarks history passwords csv json migration',
      flow: 'luma flow sync phone mobile qr code port network adapter firewall relay',
      shortcuts: 'keyboard shortcuts hotkeys about version profile directory reset defaults',
    };

    const existingShell = stage.querySelector('.settings-layout');
    if (!existingShell) {
      const activeSectionMeta = sections.find(([id]) => id === activeSettingsTab) || sections[0];
      stage.innerHTML = `
        <div class="settings-layout">
          <nav class="settings-nav">
            <div class="settings-nav-head">
              <h2>Settings</h2>
              <div class="settings-search-wrap">
                <span class="settings-search-ico"><svg viewBox="0 -960 960 960" width="16" height="16" fill="currentColor"><path d="M378-329q-108.16 0-183.08-75Q120-479 120-585t75-181q75-75 181.5-75t181 75Q632-691 632-584.85 632-542 618-502q-14 40-42 75l242 240q9 8.56 9 21.78T818-143q-9 9-22.22 9-13.22 0-21.78-9L533-384q-30 26-69.96 40.5Q423.08-329 378-329Zm-1-60q81.25 0 138.13-57.5Q572-504 572-585t-56.87-138.5Q458.25-781 377-781q-82.08 0-139.54 57.5Q180-666 180-585t57.46 138.5Q294.92-389 377-389Z"/></svg></span>
                <input id="settingsFilterInput" type="text" placeholder="Filter settings..." autocomplete="off" />
              </div>
            </div>
            <div class="settings-nav-list">
              ${sections
                .map(
                  ([id, label, ico]) =>
                    `<button type="button" data-sec="${id}" class="${activeSettingsTab === id ? 'active' : ''}"><span class="snav-ico">${ico}</span><span>${label}</span></button>`
                )
                .join('')}
            </div>
          </nav>
          <div class="settings-main">
            <div class="settings-section-header">
              <span class="settings-section-ico" id="settingsSectionIco">${activeSectionMeta[2]}</span>
              <h1 id="settingsSectionTitle">${activeSectionMeta[1]}</h1>
            </div>
            <div id="settingsBody"></div>
          </div>
        </div>
      `;

      stage.querySelectorAll('.settings-nav-list button[data-sec]').forEach((btn) => {
        btn.addEventListener('click', () => {
          const nextSec = btn.dataset.sec;
          if (!nextSec || nextSec === activeSettingsTab) return;
          activeSettingsTab = nextSec;
          renderSettingsBody(true);
        });
      });

      const filterInput = stage.querySelector('#settingsFilterInput');
      if (filterInput) {
        filterInput.addEventListener('input', () => applySettingsFilter());
      }
    }

    function applySettingsFilter() {
      const filterInput = stage.querySelector('#settingsFilterInput');
      const bodyEl = stage.querySelector('#settingsBody');
      if (!filterInput || !bodyEl) return;
      const q = filterInput.value.trim().toLowerCase();

      const matchedSections = [];
      stage.querySelectorAll('.settings-nav-list button[data-sec]').forEach((btn) => {
        const secId = btn.dataset.sec;
        const hit = !q || (sectionKeywords[secId] || '').includes(q) || btn.textContent.toLowerCase().includes(q);
        btn.classList.toggle('snav-dim', !!q && !hit);
        btn.classList.toggle('snav-match', !!q && hit && secId !== activeSettingsTab);
        if (q && hit && secId !== activeSettingsTab) {
          matchedSections.push({ id: secId, label: btn.textContent.trim() });
        }
      });

      let visibleCards = 0;
      bodyEl.querySelectorAll('.settings-card').forEach((card) => {
        if (card.id === 'settingsCrossHint') return;
        if (!q) {
          card.style.display = '';
          card.querySelectorAll('.setting-row').forEach((r) => (r.style.display = ''));
          visibleCards++;
          return;
        }
        const rows = Array.from(card.querySelectorAll('.setting-row'));
        if (!rows.length) {
          const ok = card.textContent.toLowerCase().includes(q);
          card.style.display = ok ? '' : 'none';
          if (ok) visibleCards++;
          return;
        }
        let anyRow = false;
        rows.forEach((r) => {
          const hit = r.textContent.toLowerCase().includes(q);
          r.style.display = hit ? '' : 'none';
          if (hit) anyRow = true;
        });
        const headingHit = (card.querySelector('h2')?.textContent || '').toLowerCase().includes(q);
        if (headingHit) {
          rows.forEach((r) => (r.style.display = ''));
          anyRow = true;
        }
        card.style.display = anyRow ? '' : 'none';
        if (anyRow) visibleCards++;
      });

      let hintEl = stage.querySelector('#settingsCrossHint');
      if (!q || visibleCards > 0) {
        if (hintEl) hintEl.remove();
      } else {
        if (!hintEl) {
          hintEl = document.createElement('div');
          hintEl.id = 'settingsCrossHint';
          hintEl.className = 'settings-card';
          bodyEl.prepend(hintEl);
        }
        if (matchedSections.length) {
          hintEl.innerHTML = `
            <div style="font-size:13px;color:var(--text-muted);margin-bottom:10px">No matches in this section — found in:</div>
            <div style="display:flex;gap:8px;flex-wrap:wrap">
              ${matchedSections.map((m) => `<button type="button" class="ghost-btn small" data-jump-sec="${esc(m.id)}">${esc(m.label)}</button>`).join('')}
            </div>`;
          hintEl.querySelectorAll('[data-jump-sec]').forEach((jb) => {
            jb.onclick = () => {
              activeSettingsTab = jb.dataset.jumpSec;
              renderSettingsBody(true);
            };
          });
        } else {
          hintEl.innerHTML = `<div style="font-size:13px;color:var(--text-muted)">No settings match "${esc(filterInput.value.trim())}".</div>`;
        }
      }
    }

    const patch = async (changes) => {
      const next = { ...ctx.settings, ...changes };
      await ctx.saveSettings(next);
      ctx.toast('Settings saved', 'settings-saved');
    };

    const refreshLiveMeta = async (keys = ['stats', 'sbStatus', 'defaultStatus']) => {
      const tasks = [];
      if (keys.includes('stats')) {
        tasks.push(window.LumaApi.getSystemStats().then((v) => { settingsMetaCache.stats = v; }).catch(() => {}));
      }
      if (keys.includes('flowStatus')) {
        tasks.push(window.LumaApi.getFlowStatus().then((v) => { settingsMetaCache.flowStatus = v; }).catch(() => {}));
      }
      if (keys.includes('sbStatus')) {
        tasks.push(window.LumaApi.getSafeBrowsingStatus().then((v) => { settingsMetaCache.sbStatus = v; }).catch(() => {}));
      }
      if (keys.includes('defaultStatus')) {
        tasks.push(window.LumaApi.getDefaultBrowserStatus().then((v) => { settingsMetaCache.defaultStatus = v; }).catch(() => {}));
      }
      await Promise.all(tasks);
    };

    function patchDynamicMetaInPlace() {
      const body = stage.querySelector('#settingsBody');
      if (!body) return;
      const stats = settingsMetaCache.stats;
      const sbStatus = settingsMetaCache.sbStatus;
      const defaultStatus = settingsMetaCache.defaultStatus;

      if (activeSettingsTab === 'general' && defaultStatus) {
        const isDefGen = !!defaultStatus.isDefault;
        const titleEl = body.querySelector('#sGenDefTitle');
        const descEl = body.querySelector('#sGenDefDesc');
        const actEl = body.querySelector('#sGenDefAction');
        if (titleEl) titleEl.textContent = isDefGen ? 'Luma is your default browser' : 'Make Luma your default browser';
        if (descEl) descEl.innerHTML = isDefGen ? 'Links from other apps open in Luma.' : 'Or type <code>luma://settings/defaultBrowser</code> anytime.';
        if (actEl) {
          actEl.innerHTML = isDefGen
            ? `<span class="pill-badge" style="background:rgba(34,197,94,0.16);color:#4ade80;font-weight:600">Default</span>`
            : `<button id="sGenMakeDefaultBtn" class="primary-btn">Make default</button>`;
          const btn = actEl.querySelector('#sGenMakeDefaultBtn');
          if (btn) {
            btn.onclick = () => {
              activeSettingsTab = 'defaultBrowser';
              renderSettingsBody(true);
            };
          }
        }
      } else if (activeSettingsTab === 'defaultBrowser' && defaultStatus) {
        renderSettingsBody(false);
      } else if (activeSettingsTab === 'privacy' && sbStatus) {
        const totalThreats = (sbStatus.malwareDomains || 0) + (sbStatus.phishingDomains || 0);
        const updatedStr = sbStatus.lastUpdated ? fmtTime(sbStatus.lastUpdated) : 'Updating in background...';
        const cntEl = body.querySelector('#sSbThreatCount');
        const updEl = body.querySelector('#sSbLastUpdated');
        if (cntEl) cntEl.textContent = `${totalThreats.toLocaleString()} threat domains active`;
        if (updEl) updEl.textContent = `Last updated: ${updatedStr}`;
      } else if (activeSettingsTab === 'performance' && stats) {
        const stEl = body.querySelector('#sPerfStatsDesc');
        if (stEl) stEl.textContent = `Currently ${stats.activeWebviews} active, ${stats.sleepingTabs} sleeping.`;
      } else if (activeSettingsTab === 'shortcuts' && stats) {
        const vEl = body.querySelector('#sAboutVer');
        const pEl = body.querySelector('#sAboutPlat');
        const dEl = body.querySelector('#sAboutDataDir');
        if (vEl) vEl.textContent = `v${stats.version || '1.0.0'} • Rust + Tauri v2 Multi-Webview Architecture`;
        if (pEl) pEl.textContent = `${stats.platform || ''} — ${stats.engine || ''}`;
        if (dEl) dEl.textContent = stats.dataDir || '';
      }
    }

    function renderSettingsBody(animate = false) {
      if (!stage.isConnected) return;
      const s = ctx.settings;
      const stats = settingsMetaCache.stats;
      const sbStatus = settingsMetaCache.sbStatus;
      const defaultStatus = settingsMetaCache.defaultStatus;

      closeCustomSelects();
      if (defaultBrowserFocusHandler) {
        window.removeEventListener('focus', defaultBrowserFocusHandler);
        defaultBrowserFocusHandler = null;
      }

      const activeSectionMeta = sections.find(([id]) => id === activeSettingsTab) || sections[0];
      stage.querySelectorAll('.settings-nav-list button[data-sec]').forEach((btn) => {
        btn.classList.toggle('active', btn.dataset.sec === activeSettingsTab);
        if (btn.dataset.sec === activeSettingsTab) {
          btn.setAttribute('aria-current', 'page');
          const nav = btn.parentElement;
          if (nav.scrollWidth > nav.clientWidth) {
            nav.scrollLeft += btn.getBoundingClientRect().left - nav.getBoundingClientRect().left
              - (nav.clientWidth - btn.offsetWidth) / 2;
          }
        } else {
          btn.removeAttribute('aria-current');
        }
      });
      const secIco = stage.querySelector('#settingsSectionIco');
      const secTitle = stage.querySelector('#settingsSectionTitle');
      if (secIco) secIco.innerHTML = activeSectionMeta[2];
      if (secTitle) secTitle.textContent = activeSectionMeta[1];

      const body = stage.querySelector('#settingsBody');
      if (!body) return;
      if (animate) {
        body.classList.remove('settings-body-swap');
        void body.offsetWidth;
        body.classList.add('settings-body-swap');
        if (stage.parentElement) stage.parentElement.scrollTop = 0;
      }

      if (activeSettingsTab === 'defaultBrowser') {
        const isDef = !!defaultStatus?.isDefault;
        const curHandler = defaultStatus?.currentHandler || 'Another browser';
        const isWin = (defaultStatus?.platform || '') === 'windows';
        body.innerHTML = `
          <div class="settings-card">
            <h2>Default browser</h2>
            <div class="setting-row" style="align-items:center;gap:16px">
              <div class="setting-info">
                <div class="setting-title" style="display:flex;align-items:center;gap:8px">
                  ${
                    isDef
                      ? `<span style="color:#4ade80;display:inline-flex"><svg viewBox="0 -960 960 960" width="18" height="18" fill="currentColor"><path d="m378-332 363-363q9-9 21.5-9t21.5 9q9 9 9 21.5t-9 21.5L399-267q-9 9-21 9t-21-9L175-449q-9-9-8.5-21.5T176-492q9-9 21.5-9t21.5 9l159 160Z"/></svg></span><span>Luma is your default browser</span>`
                      : `<span>Make Luma your default browser</span>`
                  }
                </div>
                <div class="setting-desc">
                  ${
                    isDef
                      ? 'Web links (http/https) and HTML files open directly in Luma.'
                      : `Current system default: <strong>${esc(curHandler)}</strong>. Set Luma as default so links from Discord, Telegram, and other apps open right in Luma.`
                  }
                </div>
              </div>
              <div style="display:flex;gap:8px;align-items:center;flex-shrink:0">
                ${
                  isDef
                    ? `<span class="pill-badge" style="background:rgba(34,197,94,0.16);color:#4ade80;font-weight:600">Default</span>`
                    : `<button id="sMakeDefaultBtn" class="primary-btn">Make default</button>`
                }
                <button id="sRefreshDefaultBtn" class="ghost-btn">Refresh</button>
              </div>
            </div>
            ${
              isWin && !isDef
                ? `<div style="margin-top:10px;padding:11px 13px;border-radius:10px;background:var(--bg-surface-2);border:1px solid var(--border);font-size:12.5px;color:var(--text-muted);line-height:1.55">
                     Clicking <strong>Make default</strong> registers Luma in Windows (no admin needed) and opens <strong>Windows Default Apps → Luma</strong>. Click <strong>Set default</strong> at the top of that Windows screen and Luma will detect it automatically when you switch back.
                   </div>`
                : ''
            }
          </div>
          <div class="settings-card">
            <h2>Registered Protocols &amp; File Types</h2>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">System registration</div>
                <div class="setting-desc">Allows Windows / your OS to route external web links into Luma tabs cleanly (single-instance).</div>
              </div>
              <span class="pill-badge">${defaultStatus?.registered ? 'Registered' : 'Not registered yet'}</span>
            </div>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Supported handlers</div>
                <div class="setting-desc">Protocols &amp; document types advertised to your OS.</div>
              </div>
              <div style="display:flex;gap:6px;flex-wrap:wrap;justify-content:flex-end">
                <span class="pill-badge">http://</span>
                <span class="pill-badge">https://</span>
                <span class="pill-badge">.html</span>
                <span class="pill-badge">.htm</span>
                <span class="pill-badge">.webp</span>
                <span class="pill-badge">.svg</span>
                <span class="pill-badge">.pdf</span>
              </div>
            </div>
          </div>
        `;

        const makeBtn = body.querySelector('#sMakeDefaultBtn');
        if (makeBtn) {
          makeBtn.onclick = async () => {
            makeBtn.disabled = true;
            const prev = makeBtn.textContent;
            makeBtn.textContent = 'Opening...';
            try {
              const [msg] = await window.LumaApi.setAsDefaultBrowser();
              ctx.toast(msg || 'Opened OS default browser settings');
            } catch (err) {
              ctx.toast(`Could not set default browser: ${err}`);
            } finally {
              makeBtn.disabled = false;
              makeBtn.textContent = prev;
              await refreshLiveMeta(['defaultStatus']);
              if (activeSettingsTab === 'defaultBrowser') renderSettingsBody(false);
            }
          };
        }
        body.querySelector('#sRefreshDefaultBtn').onclick = async () => {
          await refreshLiveMeta(['defaultStatus']);
          if (activeSettingsTab === 'defaultBrowser') renderSettingsBody(false);
        };

        defaultBrowserFocusHandler = async () => {
          if (activeSettingsTab !== 'defaultBrowser') return;
          const fresh = await window.LumaApi.getDefaultBrowserStatus().catch(() => null);
          if (fresh && fresh.isDefault !== isDef) {
            settingsMetaCache.defaultStatus = fresh;
            if (fresh.isDefault) ctx.toast('Luma is now your default browser!');
            renderSettingsBody(false);
          }
        };
        window.addEventListener('focus', defaultBrowserFocusHandler);
      } else if (activeSettingsTab === 'general') {
        const isDefGen = !!defaultStatus?.isDefault;
        body.innerHTML = `
          <div class="settings-card">
            <h2>Default Browser</h2>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title" id="sGenDefTitle">${isDefGen ? 'Luma is your default browser' : 'Make Luma your default browser'}</div>
                <div class="setting-desc" id="sGenDefDesc">${isDefGen ? 'Links from other apps open in Luma.' : 'Or type <code>luma://settings/defaultBrowser</code> anytime.'}</div>
              </div>
              <div id="sGenDefAction">
                ${
                  isDefGen
                    ? `<span class="pill-badge" style="background:rgba(34,197,94,0.16);color:#4ade80;font-weight:600">Default</span>`
                    : `<button id="sGenMakeDefaultBtn" class="primary-btn">Make default</button>`
                }
              </div>
            </div>
          </div>
          <div class="settings-card">
            <h2>On Startup</h2>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Startup behavior</div>
                <div class="setting-desc">Choose what opens when you launch Luma.</div>
              </div>
              <select id="sStartupMode" class="select-input">
                <option value="restore" ${s.startupMode === 'restore' ? 'selected' : ''}>Continue where I left off (lazy sleep tabs)</option>
                <option value="newtab" ${s.startupMode === 'newtab' ? 'selected' : ''}>Open the New Tab page</option>
                <option value="urls" ${s.startupMode === 'urls' ? 'selected' : ''}>Open specific pages</option>
              </select>
            </div>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Startup URLs (one per line)</div>
                <div class="setting-desc">Used when "Open specific pages" is selected.</div>
              </div>
              <textarea id="sStartupUrls" class="textarea-input" rows="3" style="width:280px">${esc((s.startupUrls || []).join('\n'))}</textarea>
            </div>
          </div>
          <div class="settings-card">
            <h2>Home Button & Omnibox</h2>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Show Home button</div>
                <div class="setting-desc">Display a quick Home button in the navigation toolbar.</div>
              </div>
              <label class="switch"><input id="sShowHome" type="checkbox" ${s.showHomeButton ? 'checked' : ''}/><span class="slider"></span></label>
            </div>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Homepage URL</div>
                <div class="setting-desc">Destination when clicking the Home button.</div>
              </div>
              <input id="sHomepage" class="text-input" style="width:260px" value="${esc(s.homepageUrl)}" />
            </div>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Live Omnibox search suggestions</div>
                <div class="setting-desc">Fetch live autocomplete suggestions as you type.</div>
              </div>
              <label class="switch"><input id="sOmniSuggest" type="checkbox" ${s.omniboxSuggestions ? 'checked' : ''}/><span class="slider"></span></label>
            </div>
          </div>
        `;
        const genDefBtn = body.querySelector('#sGenMakeDefaultBtn');
        if (genDefBtn) {
          genDefBtn.onclick = () => {
            activeSettingsTab = 'defaultBrowser';
            renderSettingsBody(true);
          };
        }
        body.querySelector('#sStartupMode').onchange = (e) => patch({ startupMode: e.target.value });
        body.querySelector('#sStartupUrls').onchange = (e) =>
          patch({
            startupUrls: e.target.value
              .split('\n')
              .map((u) => u.trim())
              .filter(Boolean),
          });
        body.querySelector('#sShowHome').onchange = (e) => patch({ showHomeButton: e.target.checked });
        body.querySelector('#sHomepage').onchange = (e) => patch({ homepageUrl: e.target.value.trim() || 'luma://newtab' });
        body.querySelector('#sOmniSuggest').onchange = (e) => patch({ omniboxSuggestions: e.target.checked });
      } else if (activeSettingsTab === 'search') {
        body.innerHTML = `
          <div class="settings-card">
            <h2>Default Search Engine</h2>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Address bar search engine</div>
                <div class="setting-desc">You can also type any engine keyword (e.g. <code>!yt rust</code> or <code>!gh tauri</code>) directly in the omnibox.</div>
              </div>
              <select id="sDefaultEngine" class="select-input">
                ${(s.searchEngines || [])
                  .map(
                    (e) =>
                      `<option value="${esc(e.id)}" ${s.defaultSearchEngine === e.id ? 'selected' : ''}>${esc(e.name)}${e.keyword ? ' (' + esc(e.keyword) + ')' : ''}</option>`
                  )
                  .join('')}
              </select>
            </div>
          </div>
          <div class="settings-card">
            <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:12px">
              <h2 style="margin:0">Manage Search Engines & Bangs</h2>
              <button id="addEngineBtn" class="primary-btn">+ Add Engine</button>
            </div>
            <div class="list-card">
              ${(s.searchEngines || [])
                .map(
                  (e) => `
                <div class="list-row">
                  <div class="list-main">
                    <div class="list-title">${esc(e.name)} ${e.keyword ? `<span class="pill-badge">${esc(e.keyword)}</span>` : ''}</div>
                    <div class="list-sub">${esc(e.urlTemplate)}</div>
                  </div>
                  <div class="list-actions">
                    ${
                      s.searchEngines.length > 1
                        ? `<button class="ghost-btn small danger del-eng" data-id="${esc(e.id)}">Remove</button>`
                        : ''
                    }
                  </div>
                </div>`
                )
                .join('')}
            </div>
          </div>
        `;
        body.querySelector('#sDefaultEngine').onchange = (e) => patch({ defaultSearchEngine: e.target.value });
        body.querySelectorAll('.del-eng').forEach((btn) => {
          btn.onclick = async () => {
            const engines = ctx.settings.searchEngines.filter((x) => x.id !== btn.dataset.id);
            const def =
              ctx.settings.defaultSearchEngine === btn.dataset.id
                ? engines[0]?.id || 'google'
                : ctx.settings.defaultSearchEngine;
            await patch({ searchEngines: engines, defaultSearchEngine: def });
            renderSettingsBody(false);
          };
        });
        body.querySelector('#addEngineBtn').onclick = () => {
          ctx.openModal({
            title: 'Add Custom Search Engine',
            bodyHtml: `
              <input id="mEngName" class="text-input" placeholder="Name (e.g. Perplexity)" />
              <input id="mEngKw" class="text-input" placeholder="Keyword bang (e.g. !px)" />
              <input id="mEngUrl" class="text-input" placeholder="URL with {query} placeholder" />
            `,
            onSave: async (dlg) => {
              const name = dlg.querySelector('#mEngName').value.trim();
              const keyword = dlg.querySelector('#mEngKw').value.trim();
              const urlTemplate = dlg.querySelector('#mEngUrl').value.trim();
              if (!name || !urlTemplate.includes('{query}')) {
                return 'Provide a name and URL containing {query}.';
              }
              const next = [
                ...ctx.settings.searchEngines,
                {
                  id: 'eng-' + Date.now(),
                  name,
                  keyword: keyword || '!' + name.toLowerCase().slice(0, 2),
                  urlTemplate,
                  suggestUrl: null,
                },
              ];
              await patch({ searchEngines: next });
              renderSettingsBody(false);
            },
          });
        };
      } else if (activeSettingsTab === 'appearance') {
        const themes = [
          { id: 'dark', label: 'Luma Night', bg: 'linear-gradient(130deg,#102954,#25194c)', bar: '#1b2342', tab: '#9299ff' },
          { id: 'light', label: 'Luma Day', bg: 'linear-gradient(130deg,#c8e8ff,#ebdcff)', bar: '#ffffff', tab: '#645bea' },
          { id: 'graphite', label: 'Graphite', bg: '#111113', bar: '#202024', tab: '#2c2c33' },
          { id: 'midnight', label: 'Midnight', bg: '#08080a', bar: '#141418', tab: '#1f1f27' },
          { id: 'nord', label: 'Nord', bg: '#242933', bar: '#3b4252', tab: '#434c5e' },
          { id: 'slate', label: 'Slate', bg: '#0f141c', bar: '#1e2633', tab: '#2c374b' },
          { id: 'system', label: 'System', bg: 'linear-gradient(135deg,#151d39 50%,#edf0ff 50%)', bar: '#27272c', tab: '#3b82f6' },
        ];
        const accents = ['#4f8cff', '#06b6d4', '#8b5cf6', '#22c55e', '#f97316', '#ec4899'];
        body.innerHTML = `
          <div class="settings-card">
            <h2>Theme & Colors</h2>
            <div class="setting-row setting-row-col">
              <div class="setting-info">
                <div class="setting-title">Color Theme</div>
                <div class="setting-desc">Switch instantly between curated palettes or match your OS.</div>
              </div>
              <div class="theme-card-grid">
                ${themes
                  .map(
                    (t) => `
                    <button type="button" class="theme-preview-card ${s.theme === t.id ? 'active' : ''}" data-theme-pick="${t.id}">
                      <span class="tp-chrome" style="background:${t.bg}">
                        <span class="tp-bar" style="background:${t.bar}">
                          <span class="tp-tab" style="background:${t.tab}"></span>
                        </span>
                      </span>
                      <span class="tp-name">${t.label}</span>
                    </button>`
                  )
                  .join('')}
              </div>
            </div>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Accent Color</div>
                <div class="setting-desc">Applied across focus rings, badges, and buttons.</div>
              </div>
              <div style="display:flex;gap:8px;align-items:center">
                ${accents
                  .map(
                    (c) =>
                      `<button type="button" aria-label="Accent ${c}" class="accent-swatch ${s.accentColor === c ? 'active' : ''}" data-accent="${c}" style="background:${c}"></button>`
                  )
                  .join('')}
                <input id="sAccentCustom" aria-label="Custom accent color" type="color" value="${esc(s.accentColor)}" style="width:28px;height:28px;border:none;background:none;cursor:pointer" />
              </div>
            </div>
          </div>
          <div class="settings-card">
            <h2>Layout & Chrome</h2>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Tab Bar Layout</div>
                <div class="setting-desc">Classic Chrome top tabs or wide-screen vertical sidebar tabs.</div>
              </div>
              <select id="sTabLayout" class="select-input">
                <option value="top" ${s.tabLayout === 'top' ? 'selected' : ''}>Top Tab Strip (Classic Chrome)</option>
                <option value="vertical" ${s.tabLayout === 'vertical' ? 'selected' : ''}>Vertical Sidebar Tabs</option>
              </select>
            </div>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Show Bookmarks Bar</div>
                <div class="setting-desc">Quick-access strip right below the address bar.</div>
              </div>
              <label class="switch"><input id="sShowBm" type="checkbox" ${s.showBookmarksBar ? 'checked' : ''}/><span class="slider"></span></label>
            </div>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Compact Density Mode</div>
                <div class="setting-desc">Tighter tab and toolbar heights for maximum webpage space.</div>
              </div>
              <label class="switch"><input id="sCompact" type="checkbox" ${s.compactMode ? 'checked' : ''}/><span class="slider"></span></label>
            </div>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Use Native OS Titlebar</div>
                <div class="setting-desc">Toggle system window borders (helpful on ChromeOS / Linux tiling WMs).</div>
              </div>
              <label class="switch"><input id="sSysTitle" type="checkbox" ${s.useSystemTitlebar ? 'checked' : ''}/><span class="slider"></span></label>
            </div>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Default Page Zoom</div>
                <div class="setting-desc">Baseline zoom for sites without a custom per-domain zoom.</div>
              </div>
              <select id="sDefZoom" class="select-input">
                ${[0.75, 0.85, 0.9, 1.0, 1.1, 1.25, 1.5]
                  .map(
                    (z) =>
                      `<option value="${z}" ${Math.abs(s.defaultZoom - z) < 0.02 ? 'selected' : ''}>${Math.round(z * 100)}%</option>`
                  )
                  .join('')}
              </select>
            </div>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">New Tab Background Style</div>
                <div class="setting-desc">Visual style for luma://newtab.</div>
              </div>
              <select id="sNtpBg" class="select-input">
                <option value="aurora" ${s.ntpBackground === 'aurora' ? 'selected' : ''}>Aurora Glow</option>
                <option value="mesh" ${s.ntpBackground === 'mesh' ? 'selected' : ''}>Teal Mesh</option>
                <option value="minimal" ${s.ntpBackground === 'minimal' ? 'selected' : ''}>Minimal Solid</option>
              </select>
            </div>
          </div>
        `;
        body.querySelectorAll('[data-theme-pick]').forEach((b) => {
          b.onclick = () => {
            const pick = b.dataset.themePick;
            body.querySelectorAll('[data-theme-pick]').forEach((el) => {
              el.classList.toggle('active', el.dataset.themePick === pick);
            });
            patch({ theme: pick });
          };
        });
        const customColor = body.querySelector('#sAccentCustom');
        body.querySelectorAll('[data-accent]').forEach((b) => {
          b.onclick = () => {
            const col = b.dataset.accent;
            body.querySelectorAll('[data-accent]').forEach((el) => {
              el.classList.toggle('active', el.dataset.accent === col);
            });
            if (customColor) customColor.value = col;
            patch({ accentColor: col });
          };
        });
        if (customColor) {
          customColor.onchange = (e) => {
            const col = e.target.value;
            body.querySelectorAll('[data-accent]').forEach((el) => {
              el.classList.toggle('active', el.dataset.accent === col);
            });
            patch({ accentColor: col });
          };
        }
        body.querySelector('#sTabLayout').onchange = (e) => patch({ tabLayout: e.target.value });
        body.querySelector('#sShowBm').onchange = (e) => patch({ showBookmarksBar: e.target.checked });
        body.querySelector('#sCompact').onchange = (e) => patch({ compactMode: e.target.checked });
        body.querySelector('#sSysTitle').onchange = (e) => patch({ useSystemTitlebar: e.target.checked });
        body.querySelector('#sDefZoom').onchange = (e) => patch({ defaultZoom: parseFloat(e.target.value) || 1.0 });
        body.querySelector('#sNtpBg').onchange = (e) => patch({ ntpBackground: e.target.value });
      } else if (activeSettingsTab === 'privacy') {
        const totalThreats = sbStatus ? (sbStatus.malwareDomains || 0) + (sbStatus.phishingDomains || 0) : 0;
        const updatedStr = sbStatus && sbStatus.lastUpdated ? fmtTime(sbStatus.lastUpdated) : 'Updating in background...';
        body.innerHTML = `
          <div class="settings-card">
            <h2>Luma Safe Browsing (Malware &amp; Phishing Protection)</h2>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Standard Safe Browsing Protection</div>
                <div class="setting-desc">Blocks known malware hosts (URLHaus), phishing sites (Phishing Army), Punycode lookalikes, '@' URL spoofing, and dangerous OS exploit links.</div>
              </div>
              <label class="switch"><input id="sSafeBrowsing" type="checkbox" ${s.safeBrowsingEnabled !== false ? 'checked' : ''}/><span class="slider"></span></label>
            </div>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Block Dangerous Downloads &amp; Windows SmartScreen</div>
                <div class="setting-desc">Cancels malware downloads, disguised double-extensions (e.g. .pdf.exe), unencrypted HTTP executables, and applies Windows Mark-of-the-Web for Defender SmartScreen.</div>
              </div>
              <label class="switch"><input id="sBlockDl" type="checkbox" ${s.blockDangerousDownloads !== false ? 'checked' : ''}/><span class="slider"></span></label>
            </div>
            <div style="display:flex;gap:10px;align-items:center;flex-wrap:wrap;margin-top:10px;padding-top:10px;border-top:1px solid var(--border)">
              <span class="pill-badge" id="sSbThreatCount">${totalThreats.toLocaleString()} threat domains active</span>
              <span style="font-size:12px;color:var(--text-muted)" id="sSbLastUpdated">Last updated: ${esc(updatedStr)}</span>
              <button id="sUpdateFeedsBtn" class="ghost-btn small">Update Threat Lists Now</button>
              <button id="sTestSafeBrowsingBtn" class="ghost-btn small">Test Safe Browsing</button>
            </div>
          </div>
          <div class="settings-card">
            <h2>Connection &amp; Browser Privacy</h2>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">HTTPS-Only Mode</div>
                <div class="setting-desc">Automatically upgrade HTTP requests to HTTPS (skips localhost & LAN IPs).</div>
              </div>
              <label class="switch"><input id="sHttps" type="checkbox" ${s.httpsOnly ? 'checked' : ''}/><span class="slider"></span></label>
            </div>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Custom User-Agent Override (Optional)</div>
                <div class="setting-desc">Leave blank to use the native engine's default User-Agent.</div>
              </div>
              <input id="sUserAgent" class="text-input" style="width:260px" value="${esc(s.userAgentOverride)}" placeholder="Default" />
            </div>
          </div>
          <div class="settings-card">
            <h2>Clear Browsing Data</h2>
            <div style="display:flex;gap:10px;align-items:center;flex-wrap:wrap">
              <select id="sClearRange" class="select-input">
                <option value="hour">Last hour</option>
                <option value="day">Last 24 hours</option>
                <option value="week">Last 7 days</option>
                <option value="all" selected>All time</option>
              </select>
              <button id="sClearDataBtn" class="ghost-btn danger">Clear History & Downloads Log</button>
            </div>
          </div>
        `;
        body.querySelector('#sSafeBrowsing').onchange = (e) => patch({ safeBrowsingEnabled: e.target.checked });
        body.querySelector('#sBlockDl').onchange = (e) => patch({ blockDangerousDownloads: e.target.checked });
        body.querySelector('#sUpdateFeedsBtn').onclick = async (e) => {
          const btn = e.currentTarget;
          btn.disabled = true;
          btn.textContent = 'Updating...';
          try {
            const st = await window.LumaApi.refreshSafeBrowsingFeeds();
            settingsMetaCache.sbStatus = st;
            ctx.toast(`Threat database updated (${(st.malwareDomains + st.phishingDomains).toLocaleString()} domains)`);
            patchDynamicMetaInPlace();
          } catch (err) {
            ctx.toast(`Feed update failed: ${err}`);
          } finally {
            btn.disabled = false;
            btn.textContent = 'Update Threat Lists Now';
          }
        };
        body.querySelector('#sTestSafeBrowsingBtn').onclick = () => {
          const testHost = ['testsafebrowsing', 'appspot', 'com'].join('.');
          ctx.createTab('https://' + testHost + '/s/malware.html', false);
        };
        body.querySelector('#sHttps').onchange = (e) => patch({ httpsOnly: e.target.checked });
        body.querySelector('#sUserAgent').onchange = (e) => patch({ userAgentOverride: e.target.value.trim() });
        body.querySelector('#sClearDataBtn').onclick = async () => {
          const range = body.querySelector('#sClearRange').value;
          await window.LumaApi.clearBrowsingData(range, true, true);
          ctx.toast('Browsing data cleared');
        };
      } else if (activeSettingsTab === 'performance') {
        body.innerHTML = `
          <div class="settings-card">
            <h2>Memory Saver</h2>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Auto-sleep inactive background tabs</div>
                <div class="setting-desc">Destroys idle tab webviews to free RAM and restores them cleanly when clicked.</div>
              </div>
              <label class="switch"><input id="sMemSaver" type="checkbox" ${s.memorySaverEnabled ? 'checked' : ''}/><span class="slider"></span></label>
            </div>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Sleep tabs after inactivity</div>
                <div class="setting-desc">Pinned tabs and the active tab are never put to sleep.</div>
              </div>
              <select id="sMemMins" class="select-input">
                ${[5, 10, 15, 30, 60, 120]
                  .map((m) => `<option value="${m}" ${s.memorySaverMinutes === m ? 'selected' : ''}>${m} minutes</option>`)
                  .join('')}
              </select>
            </div>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Maximum live webviews</div>
                <div class="setting-desc">Hard ceiling on simultaneous active webviews (oldest background tabs auto-sleep).</div>
              </div>
              <input id="sMaxWv" type="number" min="2" max="40" class="text-input" style="width:90px" value="${s.maxActiveWebviews}" />
            </div>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Instant RAM Cleanup</div>
                <div class="setting-desc" id="sPerfStatsDesc">Currently ${stats ? `${stats.activeWebviews} active, ${stats.sleepingTabs} sleeping` : 'running'}.</div>
              </div>
              <button id="sSleepNow" class="primary-btn">Sleep Background Tabs Now</button>
            </div>
          </div>
        `;
        body.querySelector('#sMemSaver').onchange = (e) => patch({ memorySaverEnabled: e.target.checked });
        body.querySelector('#sMemMins').onchange = (e) => patch({ memorySaverMinutes: parseInt(e.target.value, 10) || 30 });
        body.querySelector('#sMaxWv').onchange = (e) => patch({ maxActiveWebviews: Math.max(2, parseInt(e.target.value, 10) || 12) });
        body.querySelector('#sSleepNow').onclick = async () => {
          const n = await window.LumaApi.sleepAllBackgroundTabs();
          ctx.toast(`Put ${n} background tab(s) to sleep`);
          await refreshLiveMeta(['stats']);
          patchDynamicMetaInPlace();
        };
      } else if (activeSettingsTab === 'downloads') {
        body.innerHTML = `
          <div class="settings-card">
            <h2>Downloads</h2>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Download folder</div>
                <div class="setting-desc">Files downloaded from websites are saved here automatically.</div>
              </div>
              <div style="display:flex;gap:8px">
                <input id="sDlDir" class="text-input" style="width:280px" value="${esc(s.downloadDir)}" />
                <button id="sOpenDlDir" class="ghost-btn">Open</button>
              </div>
            </div>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Notify when downloads finish</div>
                <div class="setting-desc">Show a toast alert whenever a download completes.</div>
              </div>
              <label class="switch"><input id="sAutoDl" type="checkbox" ${s.autoOpenDownloadsPanel ? 'checked' : ''}/><span class="slider"></span></label>
            </div>
          </div>
        `;
        body.querySelector('#sDlDir').onchange = (e) => patch({ downloadDir: e.target.value.trim() });
        body.querySelector('#sOpenDlDir').onclick = () => window.LumaApi.openPath(ctx.settings.downloadDir, false);
        body.querySelector('#sAutoDl').onchange = (e) => patch({ autoOpenDownloadsPanel: e.target.checked });
      } else if (activeSettingsTab === 'import') {
        body.innerHTML = `
          <div class="settings-card">
            <h2>1-Click Import from Local Chrome Profile</h2>
            <div style="color:var(--text-muted);font-size:12.5px;margin-bottom:14px">
              Safely imports Bookmarks and Browsing History directly from your local Google Chrome / Chromium profiles (works even while Chrome is open).
            </div>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Bookmarks</div>
                <div class="setting-desc">Imports Bookmarks Bar &amp; folders without duplicating existing items.</div>
              </div>
              <label class="switch"><input id="impBmChk" type="checkbox" checked /><span class="slider"></span></label>
            </div>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Browsing History</div>
                <div class="setting-desc">Imports up to 1,500 most recent visited URLs &amp; titles per profile.</div>
              </div>
              <label class="switch"><input id="impHistChk" type="checkbox" checked /><span class="slider"></span></label>
            </div>
            <div style="display:flex;gap:10px;align-items:center;margin-top:12px;flex-wrap:wrap">
              <button id="impChromeLocalBtn" class="primary-btn">Import Chrome Bookmarks &amp; History</button>
              <span id="impLocalStatus" style="font-size:12.5px;color:var(--text-muted)"></span>
            </div>
          </div>

          <div class="settings-card">
            <h2>Import Saved Logins &amp; Passwords from Chrome</h2>
            <div style="color:var(--text-muted);font-size:12.5px;line-height:1.55;margin-bottom:12px">
              Chrome encrypts its internal password database with OS-bound keys, so import your logins cleanly via Chrome's official export:
              <ol style="margin:6px 0 8px 18px;padding:0">
                <li>In Google Chrome, open <code>chrome://password-manager/settings</code>.</li>
                <li>Click <strong>Download file</strong> next to <strong>Export passwords</strong> to save <code>Chrome Passwords.csv</code>.</li>
                <li>Upload that CSV file below — Luma imports every login into your local <strong>Passwords &amp; Logins</strong> vault for 1-click autofill.</li>
              </ol>
            </div>
            <div style="display:flex;gap:8px;flex-wrap:wrap;align-items:center">
              <input id="impPassCsvFile" type="file" accept=".csv,text/csv" class="hidden" />
              <button id="impPassCsvBtn" class="primary-btn">Import Chrome Passwords (.csv)</button>
              <button id="openPasswordsVaultBtn" class="ghost-btn">Open Passwords Vault (luma://passwords)</button>
            </div>
          </div>

          <div class="settings-card">
            <h2>Manual Bookmarks File Import</h2>
            <div style="color:var(--text-muted);font-size:12.5px;margin-bottom:10px">
              Import a Chrome <code>bookmarks.html</code> export or a raw Chrome <code>Bookmarks</code> JSON file.
            </div>
            <div style="display:flex;gap:8px;flex-wrap:wrap">
              <input id="impBmManualFile" type="file" accept=".html,.htm,.json,*" class="hidden" />
              <button id="impBmManualBtn" class="ghost-btn">Upload Bookmarks HTML / JSON</button>
            </div>
          </div>
        `;

        body.querySelector('#impChromeLocalBtn').onclick = async () => {
          const bm = body.querySelector('#impBmChk').checked;
          const hist = body.querySelector('#impHistChk').checked;
          const statusEl = body.querySelector('#impLocalStatus');
          statusEl.textContent = 'Scanning Chrome profiles...';
          try {
            const res = await window.LumaApi.importChromeLocalData(bm, hist);
            statusEl.textContent = res.message;
            await ctx.refreshBookmarksBar();
            ctx.toast(res.message);
          } catch (err) {
            statusEl.textContent = String(err);
            ctx.toast(`Import failed: ${err}`);
          }
        };

        body.querySelector('#impPassCsvBtn').onclick = () => body.querySelector('#impPassCsvFile').click();
        body.querySelector('#impPassCsvFile').onchange = async (e) => {
          const f = e.target.files?.[0];
          if (!f) return;
          try {
            const csv = await f.text();
            const n = await window.LumaApi.importChromePasswordsCsv(csv);
            ctx.toast(`Imported ${n} login(s) into Luma Passwords`);
          } catch (err) {
            ctx.toast(`CSV import failed: ${err}`);
          }
          e.target.value = '';
        };

        body.querySelector('#openPasswordsVaultBtn').onclick = () => ctx.navigateActive('luma://passwords');

        body.querySelector('#impBmManualBtn').onclick = () => body.querySelector('#impBmManualFile').click();
        body.querySelector('#impBmManualFile').onchange = async (e) => {
          const f = e.target.files?.[0];
          if (!f) return;
          try {
            const text = await f.text();
            const trimmed = text.trim();
            const n = trimmed.startsWith('{')
              ? await window.LumaApi.importChromeBookmarksJson(text)
              : await window.LumaApi.importBookmarksHtml(text);
            await ctx.refreshBookmarksBar();
            ctx.toast(`Imported ${n} bookmark(s)`);
          } catch (err) {
            ctx.toast(`Bookmark import failed: ${err}`);
          }
          e.target.value = '';
        };
      } else if (activeSettingsTab === 'flow') {
        body.innerHTML = `
          <div class="settings-card">
            <h2>Luma Flow (Cloudflare Relay)</h2>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Enable Luma Flow Sync</div>
                <div class="setting-desc">Sync end-to-end encrypted notes, links, photos, and files with your phone via your Cloudflare Worker relay.</div>
              </div>
              <label class="switch"><input id="sFlowOn" type="checkbox" ${s.flowEnabled ? 'checked' : ''}/><span class="slider"></span></label>
            </div>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Cloudflare Relay URL</div>
                <div class="setting-desc">Your deployed Cloudflare Worker HTTPS URL (e.g. https://luma-flow-relay.&lt;you&gt;.workers.dev).</div>
              </div>
              <input id="sFlowRelay" class="text-input" style="width:260px" value="${esc(s.flowRemoteRelayUrl)}" placeholder="https://luma-flow-relay.you.workers.dev" />
            </div>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Device Name</div>
                <div class="setting-desc">Label shown on messages sent from this desktop.</div>
              </div>
              <input id="sFlowDev" class="text-input" style="width:220px" value="${esc(s.flowDeviceName)}" />
            </div>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Max File Upload Size (MB)</div>
                <div class="setting-desc">Per-file limit for Flow transfers (up to 100 MB on Cloudflare Relay).</div>
              </div>
              <input id="sFlowMaxMb" type="number" min="1" max="100" class="text-input" style="width:90px" value="${Math.min(100, s.flowMaxUploadMb || 100)}" />
            </div>
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-title">Auto-open incoming links in a new tab</div>
                <div class="setting-desc">When your phone sends a URL to Flow, open it immediately in Luma.</div>
              </div>
              <label class="switch"><input id="sFlowAutoOpen" type="checkbox" ${s.flowAutoOpenLinks ? 'checked' : ''}/><span class="slider"></span></label>
            </div>
          </div>
        `;
        body.querySelector('#sFlowOn').onchange = (e) => patch({ flowEnabled: e.target.checked });
        body.querySelector('#sFlowRelay').onchange = (e) => patch({ flowRemoteRelayUrl: e.target.value.trim() });
        body.querySelector('#sFlowDev').onchange = (e) => patch({ flowDeviceName: e.target.value.trim() || 'Luma Desktop' });
        body.querySelector('#sFlowMaxMb').onchange = (e) => patch({ flowMaxUploadMb: Math.min(100, Math.max(1, parseInt(e.target.value, 10) || 100)) });
        body.querySelector('#sFlowAutoOpen').onchange = (e) => patch({ flowAutoOpenLinks: e.target.checked });
      } else if (activeSettingsTab === 'shortcuts') {
        const keys = [
          ['Ctrl + T', 'New Tab'],
          ['Ctrl + Shift + N', 'New Incognito Tab'],
          ['Ctrl + W', 'Close Active Tab'],
          ['Ctrl + Shift + T', 'Reopen Closed Tab'],
          ['Ctrl + L / Alt + D', 'Focus Omnibox'],
          ['Ctrl + R / F5', 'Reload Tab'],
          ['Ctrl + F', 'Find in Page'],
          ['Ctrl + D', 'Bookmark Current Page'],
          ['Ctrl + H', 'Open History'],
          ['Ctrl + J', 'Open Downloads'],
          ['Ctrl + ,', 'Open Settings'],
          ['Ctrl + Shift + F', 'Toggle Luma Flow Drawer'],
          ['Ctrl + Shift + B', 'Toggle Vertical / Top Tabs'],
          ['Ctrl + + / - / 0', 'Zoom In / Out / Reset'],
          ['Ctrl + Tab / 1-9', 'Switch Tabs'],
          ['F11 / F12', 'Fullscreen / DevTools'],
        ];
        body.innerHTML = `
          <div class="settings-card">
            <h2>Keyboard Shortcuts</h2>
            <div class="list-card">
              ${keys
                .map(
                  ([k, d]) => `<div class="list-row"><div class="list-title">${d}</div><span class="pill-badge">${k}</span></div>`
                )
                .join('')}
            </div>
          </div>
          <div class="settings-card">
            <h2>About Luma Browser</h2>
            <div class="setting-row"><div class="setting-info"><div class="setting-title">Version</div><div class="setting-desc" id="sAboutVer">v${esc(stats?.version || '1.0.0')} • Rust + Tauri v2 Multi-Webview Architecture</div></div></div>
            <div class="setting-row"><div class="setting-info"><div class="setting-title">Platform & Native Engine</div><div class="setting-desc" id="sAboutPlat">${esc(stats?.platform || '')} — ${esc(stats?.engine || '')}</div></div></div>
            <div class="setting-row"><div class="setting-info"><div class="setting-title">Profile Data Directory</div><div class="setting-desc" id="sAboutDataDir">${esc(stats?.dataDir || '')}</div></div><button id="openDataDirBtn" class="ghost-btn">Copy Path</button></div>
            <div class="setting-row"><div class="setting-info"><div class="setting-title">Reset All Settings</div><div class="setting-desc">Restores default preferences without deleting bookmarks or Flow items.</div></div><button id="resetAllBtn" class="ghost-btn danger">Reset to Defaults</button></div>
          </div>
        `;
        body.querySelector('#openDataDirBtn').onclick = () => {
          const dir = settingsMetaCache.stats?.dataDir;
          if (dir) {
            copyText(ctx, dir, 'Profile path copied');
          }
        };
        body.querySelector('#resetAllBtn').onclick = async () => {
          const fresh = await window.LumaApi.resetSettings();
          ctx.applySettings(fresh);
          ctx.toast('Settings reset to defaults');
          renderSettingsBody(false);
        };
      }

      upgradeSelects(body);
      applySettingsFilter();
    }

    // Render instantly with zero IPC wait, then refresh dynamic metadata in parallel in the background
    renderSettingsBody(false);
    if (!opts.skipMetaRefresh) {
      refreshLiveMeta(['stats', 'sbStatus', 'defaultStatus']).then(() => {
        if (seq !== settingsRenderSeq) return;
        if (!stage.querySelector('.settings-layout')) return;
        patchDynamicMetaInPlace();
      });
    }
  }

  async function renderHistory(stage, ctx, initialQuery = '') {
    let activeFilter = 'all';
    let currentQuery = String(initialQuery || '');
    let allEntries = [];
    let reqSeq = 0;
    let debounceTimer = null;
    pageLifetime.signal.addEventListener('abort', () => clearTimeout(debounceTimer));

    const ICO_SEARCH = `<svg viewBox="0 -960 960 960" width="16" height="16" fill="currentColor"><path d="M378-329q-108.16 0-183.08-75Q120-479 120-585t75-181q75-75 181.5-75t181 75Q632-691 632-584.85 632-542 618-502q-14 40-42 75l242 240q9 8.56 9 21.78T818-143q-9 9-22.22 9-13.22 0-21.78-9L533-384q-30 26-69.96 40.5Q423.08-329 378-329Zm-1-60q81.25 0 138.13-57.5Q572-504 572-585t-56.87-138.5Q458.25-781 377-781q-82.08 0-139.54 57.5Q180-666 180-585t57.46 138.5Q294.92-389 377-389Z"/></svg>`;
    const ICO_CLOSE = `<svg viewBox="0 -960 960 960" width="15" height="15" fill="currentColor"><path d="M480-438 270-228q-9 9-21 9t-21-9q-9-9-9-21t9-21l210-210-210-210q-9-9-9-21t9-21q9-9 21-9t21 9l210 210 210-210q9-9 21-9t21 9q9 9 9 21t-9 21L522-480l210 210q9 9 9 21t-9 21q-9 9-21 9t-21-9L480-438Z"/></svg>`;
    const ICO_GLOBE = `<svg viewBox="0 -960 960 960" width="15" height="15" fill="currentColor"><path d="M480-80q-82 0-155-31.5t-127.5-86Q143-252 111.5-325T80-480q0-83 31.5-156t86-127Q252-817 325-848.5T480-880q83 0 156 31.5T763-763q54 54 85.5 127T880-480q0 82-31.5 155T763-197.5q-54 54.5-127 86T480-80Zm0-60q29 0 56-16.5t45-47.5H379q18 31 45 47.5T480-140Zm-133-20q-15-24-25-51.5T306-270H194q28 45 67 74.5T347-160Zm266 0q47-15 86-44.5t67-74.5H654q-6 31-16 58.5T613-160ZM166-330h128q-4-27-6-55t-2-55q0-28 2-55.5t6-54.5H166q-13 33-19.5 68T140-480q0 37 6.5 72t19.5 78Zm190 0h248q5-29 7.5-56.5T614-440q0-26-2.5-53.5T604-550H356q-5 29-7.5 56.5T346-440q0 26 2.5 53.5T356-330Zm310 0h128q13-33 19.5-68t6.5-72q0-37-6.5-72T794-610H666q4 27 6 54.5t2 55.5q0 27-2 55t-6 55Zm-12-340h112q-28-45-67-74.5T613-780q15 24 25 51.5t16 58.5Zm-275 0h202q-18-31-45-47.5T480-734q-29 0-56 16.5T379-670Zm-185 0h112q6-31 16-58.5t25-51.5q-47 15-86 44.5T194-670Z"/></svg>`;
    const ICO_NEWTAB = `<svg viewBox="0 -960 960 960" width="15" height="15" fill="currentColor"><path d="M200-120q-33 0-56.5-23.5T120-200v-560q0-33 23.5-56.5T200-840h280v80H200v560h560v-280h80v280q0 33-23.5 56.5T760-120H200Zm188-212-56-56 372-372H560v-80h280v280h-80v-144L388-332Z"/></svg>`;
    const ICO_COPY = `<svg viewBox="0 -960 960 960" width="15" height="15" fill="currentColor"><path d="M360-240q-33 0-56.5-23.5T280-320v-480q0-33 23.5-56.5T360-880h360q33 0 56.5 23.5T800-800v480q0 33-23.5 56.5T720-240H360Zm0-80h360v-480H360v480ZM200-80q-33 0-56.5-23.5T120-160v-560h80v560h440v80H200Z"/></svg>`;
    const ICO_TRASH = `<svg viewBox="0 -960 960 960" width="15" height="15" fill="currentColor"><path d="M280-120q-33 0-56.5-23.5T200-200v-520h-40v-80h200v-40h240v40h200v80h-40v520q0 33-23.5 56.5T680-120H280Zm400-600H280v520h400v-520ZM360-280h80v-360h-80v360Zm160 0h80v-360h-80v360Z"/></svg>`;

    const navFilters = [
      ['all', 'All history', `<svg viewBox="0 -960 960 960" width="17" height="17" fill="currentColor"><path d="M480-120q-138 0-240.5-91.5T122-440h82q14 104 92.5 172T480-200q117 0 198.5-81.5T760-480q0-117-81.5-198.5T480-760q-69 0-129 32t-101 88h110v80H120v-240h80v94q51-64 124.5-99T480-840q75 0 140.5 28.5t114 77q48.5 48.5 77 114T840-480q0 75-28.5 140.5t-77 114q-48.5 48.5-114 77T480-120Zm112-192L440-464v-216h80v184l128 128-56 56Z"/></svg>`],
      ['today', 'Today', `<svg viewBox="0 -960 960 960" width="17" height="17" fill="currentColor"><path d="M200-80q-33 0-56.5-23.5T120-160v-560q0-33 23.5-56.5T200-800h40v-80h80v80h320v-80h80v80h40q33 0 56.5 23.5T840-720v560q0 33-23.5 56.5T760-80H200Zm0-80h560v-400H200v400Zm160-120q-33 0-56.5-23.5T280-360q0-33 23.5-56.5T360-440q33 0 56.5 23.5T440-360q0 33-23.5 56.5T360-280Z"/></svg>`],
      ['yesterday', 'Yesterday', `<svg viewBox="0 -960 960 960" width="17" height="17" fill="currentColor"><path d="M480-80q-83 0-156-31.5T197-197q-54-54-85.5-127T80-480q0-83 31.5-156T197-763q54-54 127-85.5T480-880q83 0 156 31.5T763-763q54 54 85.5 127T880-480q0 83-31.5 156T763-197q-54 54-127 85.5T480-80Zm0-80q134 0 227-93t93-227q0-134-93-227t-227-93q-134 0-227 93t-93 227q0 134 93 227t227 93Zm112-152 56-56-128-128v-184h-80v216l152 152Z"/></svg>`],
      ['week', 'Last 7 days', `<svg viewBox="0 -960 960 960" width="17" height="17" fill="currentColor"><path d="M200-80q-33 0-56.5-23.5T120-160v-560q0-33 23.5-56.5T200-800h40v-80h80v80h320v-80h80v80h40q33 0 56.5 23.5T840-720v560q0 33-23.5 56.5T760-80H200Zm0-80h560v-400H200v400Zm0-480h560v-80H200v80Z"/></svg>`],
      ['frequent', 'Most visited', `<svg viewBox="0 -960 960 960" width="17" height="17" fill="currentColor"><path d="m136-240-56-56 296-298 160 160 208-206H640v-80h240v240h-80v-104L536-320 376-480 136-240Z"/></svg>`],
    ];

    stage.innerHTML = `
      <div class="history-layout">
        <aside class="history-nav">
          <div class="history-nav-head">
            <h2>History</h2>
            <div class="history-search-wrap">
              <span class="history-search-ico">${ICO_SEARCH}</span>
              <input id="histSearch" type="text" placeholder="Search history..." autocomplete="off" value="${esc(currentQuery)}" />
              <button type="button" id="histSearchClear" class="history-clear-x ${currentQuery ? '' : 'hidden'}" title="Clear search">${ICO_CLOSE}</button>
            </div>
          </div>
          <div class="history-nav-list" id="histNavList">
            ${navFilters
              .map(
                ([id, label, ico]) =>
                  `<button type="button" data-hfilter="${id}" class="${activeFilter === id ? 'active' : ''}"><span class="snav-ico">${ico}</span><span>${label}</span><span class="hnav-cnt" data-hcnt="${id}"></span></button>`
              )
              .join('')}
          </div>
          <div class="history-nav-divider"></div>
          <button type="button" id="histOpenClearModal" class="history-clear-action">
            <span class="snav-ico">${ICO_TRASH}</span>
            <span>Clear browsing data...</span>
          </button>
        </aside>
        <main class="history-main">
          <div class="history-head">
            <div class="history-head-left">
              <h1 id="histSectionTitle">All history</h1>
              <span class="history-count-pill" id="histCountPill"></span>
            </div>
          </div>
          <div id="histTimeline"></div>
        </main>
      </div>
    `;

    const searchInput = stage.querySelector('#histSearch');
    const clearXBtn = stage.querySelector('#histSearchClear');
    const timelineEl = stage.querySelector('#histTimeline');
    const titleEl = stage.querySelector('#histSectionTitle');
    const countPill = stage.querySelector('#histCountPill');

    const startOfDayTs = (daysAgo = 0) => {
      const d = new Date();
      d.setHours(0, 0, 0, 0);
      d.setDate(d.getDate() - daysAgo);
      return Math.floor(d.getTime() / 1000);
    };

    const formatClock = (epochSec) => {
      if (!epochSec) return '';
      const d = new Date(epochSec * 1000);
      return d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
    };

    const formatDayHeading = (epochSec) => {
      if (!epochSec) return { key: 'unknown', label: 'Earlier' };
      const d = new Date(epochSec * 1000);
      const dayStart = new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
      const todayStart = new Date();
      todayStart.setHours(0, 0, 0, 0);
      const diffDays = Math.round((todayStart.getTime() - dayStart) / 86400000);
      const fullDate = d.toLocaleDateString([], { weekday: 'long', month: 'short', day: 'numeric', year: d.getFullYear() !== todayStart.getFullYear() ? 'numeric' : undefined });
      if (diffDays === 0) return { key: 'today', label: `Today — ${fullDate}` };
      if (diffDays === 1) return { key: 'yesterday', label: `Yesterday — ${fullDate}` };
      return { key: String(dayStart), label: fullDate };
    };

    const hostLabel = (url) => {
      const h = window.LumaApi.hostOf ? window.LumaApi.hostOf(url) : '';
      return h || String(url || '');
    };

    const updateFilterCounts = () => {
      const todayTs = startOfDayTs(0);
      const yestTs = startOfDayTs(1);
      const weekTs = startOfDayTs(6);
      const counts = {
        all: allEntries.length,
        today: 0,
        yesterday: 0,
        week: 0,
        frequent: 0,
      };
      for (const h of allEntries) {
        const ts = Number(h.lastVisited || 0);
        if (ts >= todayTs) counts.today++;
        else if (ts >= yestTs && ts < todayTs) counts.yesterday++;
        if (ts >= weekTs) counts.week++;
        if ((h.visitCount || 1) > 1) counts.frequent++;
      }
      stage.querySelectorAll('[data-hcnt]').forEach((el) => {
        const k = el.dataset.hcnt;
        const n = counts[k] || 0;
        el.textContent = n > 0 ? String(n) : '';
      });
    };

    const renderRowHtml = (h) => {
      const host = hostLabel(h.url);
      const normHost = ctx.normalizeFavHost ? ctx.normalizeFavHost(h.url) : host.toLowerCase();
      const cachedFav = ctx.getCachedFavicon ? ctx.getCachedFavicon(h.url) : '';
      const favInner = cachedFav
        ? `<img src="${esc(cachedFav)}" alt="" loading="lazy" />`
        : ICO_GLOBE;
      const visits = Number(h.visitCount || 1);
      const titleTxt = (h.title && h.title.trim()) ? h.title.trim() : host;
      return `
        <div class="history-row" data-id="${h.id}" data-url="${esc(h.url)}" title="${esc(h.url)}">
          <span class="history-time">${esc(formatClock(h.lastVisited))}</span>
          <span class="history-fav" data-fav-host="${esc(normHost)}">${favInner}</span>
          <div class="history-info">
            <span class="history-title">${esc(titleTxt)}</span>
            <span class="history-host">${esc(host)}</span>
          </div>
          ${visits > 1 ? `<span class="history-visits" title="${visits} visits">${visits}×</span>` : ''}
          <div class="history-actions">
            <button type="button" class="history-icon-btn hist-newtab" data-url="${esc(h.url)}" title="Open in new tab">${ICO_NEWTAB}</button>
            <button type="button" class="history-icon-btn hist-copy" data-url="${esc(h.url)}" title="Copy link">${ICO_COPY}</button>
            <button type="button" class="history-icon-btn danger hist-del" data-id="${h.id}" title="Remove from history">${ICO_CLOSE}</button>
          </div>
        </div>`;
    };

    const renderTimeline = () => {
      const q = currentQuery.trim().toLowerCase();
      const todayTs = startOfDayTs(0);
      const yestTs = startOfDayTs(1);
      const weekTs = startOfDayTs(6);

      let filtered = allEntries.filter((h) => {
        if (q) {
          const t = String(h.title || '').toLowerCase();
          const u = String(h.url || '').toLowerCase();
          if (!t.includes(q) && !u.includes(q)) return false;
        }
        const ts = Number(h.lastVisited || 0);
        if (activeFilter === 'today') return ts >= todayTs;
        if (activeFilter === 'yesterday') return ts >= yestTs && ts < todayTs;
        if (activeFilter === 'week') return ts >= weekTs;
        if (activeFilter === 'frequent') return h.visitCount > 1;
        return true;
      });

      if (activeFilter === 'frequent') {
        filtered = [...filtered].sort((a, b) => (b.visitCount || 1) - (a.visitCount || 1) || (b.lastVisited || 0) - (a.lastVisited || 0));
      }

      const activeMeta = navFilters.find(([id]) => id === activeFilter) || navFilters[0];
      titleEl.textContent = q ? `Search results for "${currentQuery.trim()}"` : activeMeta[1];
      countPill.textContent = filtered.length ? `${filtered.length} ${filtered.length === 1 ? 'item' : 'items'}` : '';

      stage.querySelectorAll('#histNavList button[data-hfilter]').forEach((b) => {
        b.classList.toggle('active', b.dataset.hfilter === activeFilter);
      });

      if (!filtered.length) {
        timelineEl.innerHTML = `
          <div class="history-empty">
            <div class="history-empty-ico">${ICO_SEARCH}</div>
            <div class="history-empty-title">${q ? 'No matching history found' : 'No browsing history here'}</div>
            <div class="history-empty-sub">${q ? 'Try a different keyword or domain name.' : 'Pages you visit in Luma will appear cleanly grouped by date.'}</div>
          </div>`;
        return;
      }

      if (ctx.primeFavicons) {
        const urlsToPrime = filtered.slice(0, 80).map((h) => h.url);
        if (urlsToPrime.length) ctx.primeFavicons(urlsToPrime);
      }

      if (activeFilter === 'frequent') {
        timelineEl.innerHTML = `
          <section class="history-group">
            <div class="history-group-head">Top visited sites</div>
            <div class="history-card">${filtered.map(renderRowHtml).join('')}</div>
          </section>`;
      } else {
        const groups = [];
        const groupMap = new Map();
        for (const h of filtered) {
          const { key, label } = formatDayHeading(h.lastVisited);
          let grp = groupMap.get(key);
          if (!grp) {
            grp = { key, label, items: [] };
            groupMap.set(key, grp);
            groups.push(grp);
          }
          grp.items.push(h);
        }
        timelineEl.innerHTML = groups
          .map(
            (g) => `
          <section class="history-group" data-group-key="${esc(g.key)}">
            <div class="history-group-head">${esc(g.label)}</div>
            <div class="history-card">${g.items.map(renderRowHtml).join('')}</div>
          </section>`
          )
          .join('');
      }
    };

    const fetchAndRender = async (queryStr) => {
      clearTimeout(debounceTimer);
      const seq = ++reqSeq;
      const rows = await window.LumaApi.getHistory(queryStr, 400).catch(() => []);
      if (seq !== reqSeq || !stage.isConnected) return;
      allEntries = Array.isArray(rows) ? rows : [];
      updateFilterCounts();
      renderTimeline();
    };

    timelineEl.addEventListener('click', async (e) => {
      const delBtn = e.target.closest('.hist-del');
      if (delBtn) {
        e.stopPropagation();
        const id = parseInt(delBtn.dataset.id, 10);
        delBtn.disabled = true;
        try {
          await window.LumaApi.deleteHistoryEntry(id);
        } catch {
          delBtn.disabled = false;
          ctx.toast('Could not remove this history entry');
          return;
        }
        if (!stage.isConnected) return;
        if (!delBtn.isConnected || currentQuery) {
          await fetchAndRender(currentQuery);
          return;
        }
        const row = delBtn.closest('.history-row');
        const group = row?.closest('.history-group');
        allEntries = allEntries.filter((x) => x.id !== id);
        if (row) {
          row.classList.add('removing');
          setTimeout(() => {
            row.remove();
            if (group && !group.querySelector('.history-row')) {
              group.remove();
            }
            if (!timelineEl.querySelector('.history-row')) {
              renderTimeline();
            } else {
              const visibleRows = timelineEl.querySelectorAll('.history-row').length;
              countPill.textContent = visibleRows ? `${visibleRows} ${visibleRows === 1 ? 'item' : 'items'}` : '';
            }
          }, 140);
        }
        updateFilterCounts();
        return;
      }

      const copyBtn = e.target.closest('.hist-copy');
      if (copyBtn) {
        e.stopPropagation();
        await copyText(ctx, copyBtn.dataset.url || '', 'Link copied', 'hist-copy');
        return;
      }

      const newTabBtn = e.target.closest('.hist-newtab');
      if (newTabBtn) {
        e.stopPropagation();
        ctx.createTab(newTabBtn.dataset.url, false);
        return;
      }

      const row = e.target.closest('.history-row');
      if (row && row.dataset.url) {
        if (e.ctrlKey || e.metaKey) {
          ctx.createTab(row.dataset.url, false);
        } else {
          ctx.navigateActive(row.dataset.url);
        }
      }
    });

    timelineEl.addEventListener('auxclick', (e) => {
      if (e.button !== 1) return;
      const row = e.target.closest('.history-row');
      if (row && row.dataset.url) {
        e.preventDefault();
        ctx.createTab(row.dataset.url, false);
      }
    });

    searchInput.addEventListener('input', () => {
      currentQuery = searchInput.value;
      reqSeq++;
      clearXBtn.classList.toggle('hidden', !currentQuery);
      renderTimeline();
      clearTimeout(debounceTimer);
      const qVal = currentQuery;
      debounceTimer = setTimeout(() => fetchAndRender(qVal), 140);
    });

    clearXBtn.addEventListener('click', () => {
      searchInput.value = '';
      currentQuery = '';
      clearXBtn.classList.add('hidden');
      searchInput.focus();
      fetchAndRender('');
    });

    stage.querySelectorAll('#histNavList button[data-hfilter]').forEach((btn) => {
      btn.addEventListener('click', () => {
        activeFilter = btn.dataset.hfilter;
        renderTimeline();
      });
    });

    stage.querySelector('#histOpenClearModal').addEventListener('click', () => {
      ctx.openModal({
        title: 'Clear Browsing Data',
        bodyHtml: `
          <div style="display:flex;flex-direction:column;gap:12px">
            <div>
              <div style="font-size:12.5px;color:var(--text-muted);margin-bottom:6px">Time range</div>
              <select id="mHistClearRange" class="select-input" style="width:100%">
                <option value="hour">Last hour</option>
                <option value="day">Last 24 hours</option>
                <option value="week">Last 7 days</option>
                <option value="all" selected>All time</option>
              </select>
            </div>
            <label style="display:flex;align-items:center;gap:10px;font-size:13px;cursor:pointer">
              <input id="mHistClearHistory" type="checkbox" checked />
              <span>Browsing history</span>
            </label>
            <label style="display:flex;align-items:center;gap:10px;font-size:13px;cursor:pointer">
              <input id="mHistClearDownloads" type="checkbox" />
              <span>Downloads list (files on disk are kept)</span>
            </label>
          </div>
        `,
        onSave: async (dlg) => {
          const range = dlg.querySelector('#mHistClearRange')?.value || 'all';
          const clearH = !!dlg.querySelector('#mHistClearHistory')?.checked;
          const clearD = !!dlg.querySelector('#mHistClearDownloads')?.checked;
          if (!clearH && !clearD) return 'Select at least one type of data to clear.';
          await window.LumaApi.clearBrowsingData(range, clearH, clearD);
          ctx.toast('Browsing data cleared');
          searchInput.value = '';
          currentQuery = '';
          clearXBtn.classList.add('hidden');
          await fetchAndRender('');
        },
      });
    });

    await fetchAndRender(currentQuery);
  }

  async function renderBookmarks(stage, ctx, filterText = '') {
    let all = await window.LumaApi.getBookmarks().catch(() => []);
    let currentFilter = String(filterText || '');

    stage.innerHTML = `
      <div class="internal-shell">
        <div class="internal-head">
          <h1>Bookmarks</h1>
          <div style="display:flex;gap:8px;flex-wrap:wrap">
            <input id="bmSearch" class="text-input" style="width:220px" placeholder="Search bookmarks..." value="${esc(currentFilter)}" autocomplete="off" />
            <button id="bmAddBtn" class="primary-btn">+ Add Bookmark</button>
            <button id="bmImportBtn" class="ghost-btn">Import Chrome HTML</button>
            <button id="bmExportBtn" class="ghost-btn">Export HTML</button>
            <input id="bmImportFile" type="file" accept=".html,.htm" class="hidden" />
          </div>
        </div>
        <div class="list-card" id="bmListCard"></div>
      </div>
    `;

    const listCard = stage.querySelector('#bmListCard');
    const renderList = () => {
      const q = currentFilter.trim().toLowerCase();
      const list = q
        ? all.filter((b) => b.title.toLowerCase().includes(q) || b.url.toLowerCase().includes(q) || b.folder.toLowerCase().includes(q))
        : all;
      listCard.innerHTML = list.length
        ? list
            .map(
              (b) => `
        <div class="list-row">
          <div class="list-main">
            <div class="list-title bm-open" data-url="${esc(b.url)}">${esc(b.title)} <span class="pill-badge">${esc(b.folder)}</span></div>
            <div class="list-sub">${esc(b.url)}</div>
          </div>
          <div class="list-actions">
            <button class="ghost-btn small bm-open" data-url="${esc(b.url)}">Open</button>
            <button class="ghost-btn small bm-edit" data-id="${esc(b.id)}">Edit</button>
            <button class="ghost-btn small danger bm-del" data-id="${esc(b.id)}">Delete</button>
          </div>
        </div>`
            )
            .join('')
        : `<div style="padding:36px;text-align:center;color:var(--text-muted)">${q ? 'No matching bookmarks.' : 'No bookmarks yet.'}</div>`;
    };

    const reloadBookmarks = async () => {
      all = await window.LumaApi.getBookmarks().catch(() => []);
      renderList();
    };

    stage.querySelector('#bmSearch').addEventListener('input', (e) => {
      currentFilter = e.target.value;
      renderList();
    });

    listCard.addEventListener('click', async (e) => {
      const openEl = e.target.closest('.bm-open');
      if (openEl) {
        ctx.navigateActive(openEl.dataset.url);
        return;
      }
      const delEl = e.target.closest('.bm-del');
      if (delEl) {
        await window.LumaApi.deleteBookmark(delEl.dataset.id);
        await ctx.refreshBookmarksBar();
        await reloadBookmarks();
        return;
      }
      const editEl = e.target.closest('.bm-edit');
      if (editEl) {
        const bm = all.find((x) => x.id === editEl.dataset.id);
        if (!bm) return;
        ctx.openModal({
          title: 'Edit Bookmark',
          bodyHtml: `
            <input id="mBmTitle" class="text-input" value="${esc(bm.title)}" placeholder="Title" />
            <input id="mBmUrl" class="text-input" value="${esc(bm.url)}" placeholder="URL" />
            <input id="mBmFolder" class="text-input" value="${esc(bm.folder)}" placeholder="Folder (e.g. Bookmarks Bar)" />
          `,
          onSave: async (dlg) => {
            if (!dlg.querySelector('#mBmUrl').value.trim()) return 'Enter a bookmark URL.';
            await window.LumaApi.updateBookmark(
              bm.id,
              dlg.querySelector('#mBmTitle').value,
              dlg.querySelector('#mBmUrl').value,
              dlg.querySelector('#mBmFolder').value || 'Bookmarks Bar'
            );
            await ctx.refreshBookmarksBar();
            await reloadBookmarks();
          },
        });
      }
    });

    stage.querySelector('#bmAddBtn').onclick = () => {
      ctx.openModal({
        title: 'Add Bookmark',
        bodyHtml: `
          <input id="mBmTitle" class="text-input" placeholder="Title" />
          <input id="mBmUrl" class="text-input" placeholder="URL (e.g. github.com)" />
          <input id="mBmFolder" class="text-input" value="Bookmarks Bar" placeholder="Folder" />
        `,
        onSave: async (dlg) => {
          const title = dlg.querySelector('#mBmTitle').value.trim();
          let url = dlg.querySelector('#mBmUrl').value.trim();
          const folder = dlg.querySelector('#mBmFolder').value.trim() || 'Bookmarks Bar';
          if (!url) return 'Enter a bookmark URL.';
          if (!/^([a-z]+:)?\/\//i.test(url) && !url.startsWith('luma://')) url = 'https://' + url;
          await window.LumaApi.addBookmark(title || url, url, folder);
          await ctx.refreshBookmarksBar();
          await reloadBookmarks();
        },
      });
    };
    stage.querySelector('#bmImportBtn').onclick = () => stage.querySelector('#bmImportFile').click();
    stage.querySelector('#bmImportFile').onchange = async (e) => {
      const f = e.target.files?.[0];
      if (!f) return;
      const html = await f.text();
      const count = await window.LumaApi.importBookmarksHtml(html);
      await ctx.refreshBookmarksBar();
      ctx.toast(`Imported ${count} bookmark(s)`);
      await reloadBookmarks();
    };
    stage.querySelector('#bmExportBtn').onclick = async () => {
      const html = await window.LumaApi.exportBookmarksHtml();
      const blob = new Blob([html], { type: 'text/html' });
      const a = document.createElement('a');
      a.href = URL.createObjectURL(blob);
      a.download = 'luma-bookmarks.html';
      a.click();
      ctx.toast('Exported luma-bookmarks.html');
    };

    renderList();
  }

  async function renderDownloads(stage, ctx) {
    const items = await window.LumaApi.getDownloads().catch(() => []);
    stage.innerHTML = `
      <div class="internal-shell">
        <div class="internal-head">
          <h1>Downloads</h1>
          <div style="display:flex;gap:8px">
            <button id="dlOpenFolderBtn" class="ghost-btn">Open Downloads Folder</button>
            <button id="dlClearBtn" class="ghost-btn danger">Clear List</button>
          </div>
        </div>
        <div class="list-card">
          ${
            items.length
              ? items
                  .map((d) => {
                    const activeMap = ctx.getActiveDownloadMap ? ctx.getActiveDownloadMap() : null;
                    const act = d.status === 'downloading' && activeMap ? activeMap.get(d.id) : null;
                    const { hasPct, pct, text: liveTxt } = window.LumaApi.downloadProgress(act);
                    return `
              <div class="list-row" ${d.status === 'downloading' ? `data-dl-live-row="${esc(d.id)}"` : ''}>
                <div class="list-main ${d.status !== 'downloading' && !String(d.status || '').includes('blocked') ? 'dl-click' : ''}" data-id="${esc(d.id)}" ${d.status !== 'downloading' && !String(d.status || '').includes('blocked') ? 'style="cursor:pointer"' : ''}>
                  <div class="list-title">${esc(d.filename)} <span class="pill-badge">${esc(d.status)}</span></div>
                  ${
                    d.status === 'downloading'
                      ? `<div class="list-sub dl-live-sub">${esc(liveTxt)}</div>
                         <div class="dl-page-bar"><div class="dl-page-fill ${hasPct ? '' : 'indet'}" ${hasPct ? `style="width:${pct}%"` : ''}></div></div>`
                      : `<div class="list-sub">${fmtSize(d.sizeBytes)} • ${esc(d.path)} • ${fmtTime(d.startedAt)}</div>`
                  }
                </div>
                <div class="list-actions">
                  ${
                    d.status === 'downloading'
                      ? `<button class="ghost-btn small danger dl-cancel" data-id="${esc(d.id)}">Cancel</button>`
                      : (String(d.status || '').includes('blocked') || d.status === 'canceled' || d.status === 'failed')
                        ? ''
                        : `<button class="ghost-btn small dl-open" data-id="${esc(d.id)}" data-path="${esc(d.path)}">Open File</button>
                           <button class="ghost-btn small dl-reveal" data-path="${esc(d.path)}">Show in Folder</button>`
                  }
                </div>
              </div>`;
                  })
                  .join('')
              : `<div style="padding:36px;text-align:center;color:var(--text-muted)">No downloads yet.</div>`
          }
        </div>
      </div>
    `;
    stage.querySelector('#dlOpenFolderBtn').onclick = () =>
      window.LumaApi.openPath(ctx.settings.downloadDir, false);
    stage.querySelector('#dlClearBtn').onclick = async () => {
      await window.LumaApi.clearDownloads();
      ctx.toast('Downloads list cleared');
      renderDownloads(stage, ctx);
    };
    stage.querySelectorAll('.dl-open, .dl-click').forEach((b) => {
      b.onclick = () => window.LumaApi.openOrRedownload(b.dataset.id).catch((e) => ctx.toast(String(e)));
    });
    stage.querySelectorAll('.dl-reveal').forEach((b) => {
      b.onclick = () => window.LumaApi.openPath(b.dataset.path, true);
    });
    stage.querySelectorAll('.dl-cancel').forEach((b) => {
      b.onclick = () => window.LumaApi.cancelDownload(b.dataset.id).catch(() => {});
    });
  }

  const CURATED_EXTENSIONS = [
    {
      id: 'curated-pip-hotkey',
      name: 'Picture-in-Picture Hotkey (Alt+P)',
      description: 'Press Alt+P on any video site (YouTube, Twitch, etc.) to pop the active video into a floating Picture-in-Picture player.',
      matchPattern: '*',
      css: '',
      code: `(function(){
  if (window.__lumaPipBound) return;
  window.__lumaPipBound = true;
  document.addEventListener('keydown', async (e) => {
    if (e.altKey && (e.key === 'p' || e.key === 'P')) {
      const v = Array.from(document.querySelectorAll('video')).find(x => x.readyState > 0) || document.querySelector('video');
      if (!v) return;
      try {
        if (document.pictureInPictureElement) await document.exitPictureInPicture();
        else await v.requestPictureInPicture();
      } catch (_) {}
    }
  });
})();`,
    },
    {
      id: 'curated-allow-copy',
      name: 'Enable Right-Click & Text Selection',
      description: 'Restores right-click context menus, copy/paste, and text selection on sites that try to block them.',
      matchPattern: '*',
      css: '* { user-select: auto !important; -webkit-user-select: auto !important; }',
      code: `(function(){
  ['contextmenu','copy','cut','selectstart'].forEach(ev => {
    window.addEventListener(ev, (e) => e.stopPropagation(), true);
  });
})();`,
    },
    {
      id: 'curated-yt-shorts',
      name: 'YouTube Shorts -> Standard Player',
      description: 'Automatically redirects YouTube Shorts URLs to the full regular video player with scrubbing and speed controls.',
      matchPattern: '*://*.youtube.com/*',
      css: '',
      code: `(function(){
  const check = () => {
    const m = location.pathname.match(/^\/shorts\/([A-Za-z0-9_-]+)/);
    if (m) location.replace('/watch?v=' + m[1]);
  };
  check();
  window.addEventListener('yt-navigate-finish', check);
})();`,
    },
    {
      id: 'curated-cookie-hide',
      name: 'Hide Annoying Cookie Banners',
      description: 'Cosmetically collapses common OneTrust, Cookiebot, and GDPR overlay banners.',
      matchPattern: '*',
      css: '#onetrust-consent-sdk, #CybotCookiebotDialog, .fc-consent-root, [id*="cookie-banner"], [class*="cookie-banner"] { display: none !important; }',
      code: '',
    },
  ];

  async function renderExtensions(stage, ctx) {
    const scripts = await window.LumaApi.getUserscripts().catch(() => []);
    stage.innerHTML = `
      <div class="internal-shell">
        <div class="internal-head">
          <div>
            <h1>Extensions &amp; Userscripts</h1>
            <div style="color:var(--text-muted);font-size:12.5px;margin-top:4px">
              Load unpacked Chrome extensions (manifest.json content scripts), install <code>.user.js</code> scripts by URL, or write custom JS/CSS.
            </div>
          </div>
          <div style="display:flex;gap:8px;flex-wrap:wrap">
            <input id="extFolderInput" type="file" webkitdirectory directory multiple class="hidden" />
            <button id="extLoadFolderBtn" class="ghost-btn">Load Unpacked Chrome Extension</button>
            <button id="extAddBtn" class="primary-btn">+ New Userscript</button>
          </div>
        </div>

        <div class="settings-card" style="margin-bottom:14px">
          <h2 style="margin-top:0">Install from Chrome Web Store</h2>
          <div style="color:var(--text-muted);font-size:12px;margin-bottom:8px;line-height:1.5">
            Browse the Chrome Web Store and click <strong>Add to Luma</strong>, or paste any Chrome Web Store URL / Extension ID below.
            Extensions like <strong>uBlock Origin Lite</strong> run independently on the top-right toolbar with their own icons and per-site controls.
          </div>
          <div style="display:flex;gap:8px;flex-wrap:wrap">
            <input id="extCwsInput" class="text-input" style="flex:1;min-width:260px" placeholder="Paste Chrome Web Store URL or Extension ID..." />
            <button id="extInstallCwsBtn" class="primary-btn">Install Extension</button>
            <button id="extInstallUboBtn" class="ghost-btn">Install uBlock Origin Lite</button>
            <button id="extOpenCwsBtn" class="ghost-btn">Browse Web Store</button>
          </div>
        </div>

        <div class="settings-card" style="margin-bottom:14px">
          <h2 style="margin-top:0">Install Userscript from HTTPS URL</h2>
          <div style="color:var(--text-muted);font-size:12px;margin-bottom:8px">
            Paste a direct HTTPS <code>.user.js</code> link (e.g. from GreasyFork or GitHub Raw). Luma automatically parses <code>@name</code>, <code>@description</code>, and Chrome <code>@match</code> patterns.
          </div>
          <div style="display:flex;gap:8px;flex-wrap:wrap">
            <input id="extUrlInput" class="text-input" style="flex:1;min-width:260px" placeholder="https://.../script.user.js" />
            <button id="extInstallUrlBtn" class="primary-btn">Install Script</button>
          </div>
        </div>

        <div class="settings-card" style="margin-bottom:14px">
          <h2 style="margin-top:0">Quick-Install Extensions</h2>
          <div style="display:grid;grid-template-columns:repeat(auto-fill,minmax(260px,1fr));gap:10px">
            ${CURATED_EXTENSIONS.map((ce) => {
              const installed = scripts.some((x) => x.name === ce.name);
              return `
                <div style="border:1px solid var(--border);border-radius:10px;padding:12px;background:var(--bg-surface-2);display:flex;flex-direction:column;justify-content:space-between;gap:8px">
                  <div>
                    <div style="font-weight:600;font-size:13.5px">${esc(ce.name)}</div>
                    <div style="color:var(--text-muted);font-size:12px;margin-top:4px;line-height:1.45">${esc(ce.description)}</div>
                  </div>
                  <div style="display:flex;justify-content:space-between;align-items:center">
                    <span class="pill-badge">${esc(ce.matchPattern)}</span>
                    <button class="${installed ? 'ghost-btn' : 'primary-btn'} small ext-curated-btn" data-cid="${esc(ce.id)}" ${installed ? 'disabled' : ''}>
                      ${installed ? 'Installed' : 'Install'}
                    </button>
                  </div>
                </div>`;
            }).join('')}
          </div>
        </div>

        <div class="list-card">
          ${scripts
            .map((sc) => {
              const lower = String(sc.name || '').toLowerCase();
              let iconSrc = sc.icon || '';
              if (sc.id === 'ext-adblock-ddkjiahe' || lower.includes('ublock origin lite')) {
                iconSrc = sc.enabled ? 'assets/icons/ubol-on.png' : 'assets/icons/ubol-off.png';
              } else if (sc.id.startsWith('ext-adblock-') || lower.includes('ublock')) {
                iconSrc = sc.enabled ? 'assets/icons/ubo-on.png' : 'assets/icons/ubo-off.png';
              } else if (sc.id === 'builtin-dark-reader' || lower.includes('dark reader')) {
                iconSrc = 'assets/icons/darkreader.png';
              }
              const iconHtml = iconSrc
                ? `<img class="ext-list-icon" src="${esc(iconSrc)}" alt="" />`
                : `<div class="ext-list-icon-fb"><svg viewBox="0 -960 960 960" width="18" height="18" fill="currentColor"><path d="M180-180h560v-173q0-9 4.5-16t12.5-11l24-11q19-8 30.5-27t11.5-40q0-21.43-11.5-39.72Q800-516 781-525l-24-11q-8.13-3.75-12.57-10.88Q740-554 740-563v-177H564q-10.66 0-18.83-7-8.17-7-10.17-18.33L530-791q-5-27-24.67-45.5-19.68-18.5-45.91-18.5Q432-855 412-836.5T387-791l-5 25.67Q380-754 371.83-747q-8.17 7-18.83 7H181v110q55 20 89 66.78t34 105.5q0 59.72-34 107.22T180-287v107Zm11 60q-29 0-50-21t-21-51v-121q0-8 5-13t13-7q45-9 75.5-43.08T244-458q0-48.03-30-82.52Q184-575 139-583q-8-2-13-7t-5-13v-126q0-30 20.5-50.5T192-800h136q6.63-48.88 43.58-81.94Q408.53-915 458.74-915q49.26 0 86.45 33.06Q582.37-848.88 590-800h139q30 0 50.5 20.5T800-729v147q38 18 60.5 49.5T883-458q0 43-22.5 75T800-334v142q0 30-20.5 51T729-120H191Zm311-338Z"/></svg></div>`;
              return `
            <div class="list-row">
              ${iconHtml}
              <div class="list-main">
                <div class="list-title">${esc(sc.name)} ${sc.builtIn ? '<span class="pill-badge">Built-in</span>' : ''} <span class="pill-badge">${esc(sc.matchPattern)}</span></div>
                <div class="list-sub">${esc(sc.description)}</div>
              </div>
              <div class="list-actions">
                <label class="switch"><input type="checkbox" class="ext-toggle" data-id="${esc(sc.id)}" ${sc.enabled ? 'checked' : ''}/><span class="slider"></span></label>
                <button class="ghost-btn small ext-edit" data-id="${esc(sc.id)}">Edit</button>
                ${!sc.builtIn ? `<button class="ghost-btn small danger ext-del" data-id="${esc(sc.id)}">Remove</button>` : ''}
              </div>
            </div>`;
            })
            .join('')}
        </div>
      </div>
    `;

    const openEditor = (existing = null) => {
      ctx.openModal({
        title: existing ? 'Edit Userscript' : 'Create Userscript',
        bodyHtml: `
          <input id="mUsName" class="text-input" placeholder="Name" value="${esc(existing?.name || '')}" />
          <input id="mUsDesc" class="text-input" placeholder="Short description" value="${esc(existing?.description || '')}" />
          <input id="mUsPat" class="text-input" placeholder="Match pattern (* or *://*.youtube.com/*, github.com)" value="${esc(existing?.matchPattern || '*')}" />
          <textarea id="mUsCss" class="textarea-input" rows="3" placeholder="Optional CSS to inject...">${esc(existing?.css || '')}</textarea>
          <textarea id="mUsCode" class="textarea-input" rows="4" placeholder="Optional JavaScript to run on page load...">${esc(existing?.code || '')}</textarea>
        `,
        onSave: async (dlg) => {
          const name = dlg.querySelector('#mUsName').value.trim();
          if (!name) return 'Enter a script name.';
          await window.LumaApi.saveUserscript({
            id: existing?.id || '',
            name,
            description: dlg.querySelector('#mUsDesc').value.trim(),
            matchPattern: dlg.querySelector('#mUsPat').value.trim() || '*',
            css: dlg.querySelector('#mUsCss').value,
            code: dlg.querySelector('#mUsCode').value,
            enabled: existing ? existing.enabled : true,
            builtIn: existing ? existing.builtIn : false,
          });
          ctx.toast('Userscript saved');
          renderExtensions(stage, ctx);
        },
      });
    };

    stage.querySelector('#extAddBtn').onclick = () => openEditor(null);

    stage.querySelector('#extInstallUboBtn').onclick = async (e) => {
      e.target.disabled = true;
      e.target.textContent = 'Installing uBlock...';
      try {
        const res = await window.LumaApi.installChromeWebstoreExtension('ddkjiahejlhfcafbddmgiahcphecmpfh');
        ctx.toast(res.message);
        renderExtensions(stage, ctx);
      } catch (err) {
        ctx.toast(String(err));
        e.target.disabled = false;
        e.target.textContent = 'Install uBlock Origin Lite';
      }
    };
    stage.querySelector('#extOpenCwsBtn').onclick = () => {
      const cws = 'https:' + '//chromewebstore.google.com/category/extensions';
      ctx.createTab(cws, false);
    };
    stage.querySelector('#extInstallCwsBtn').onclick = async (e) => {
      const val = stage.querySelector('#extCwsInput').value.trim();
      if (!val) return;
      e.target.disabled = true;
      e.target.textContent = 'Installing...';
      try {
        const res = await window.LumaApi.installChromeWebstoreExtension(val);
        ctx.toast(res.message);
        renderExtensions(stage, ctx);
      } catch (err) {
        ctx.toast(String(err));
        e.target.disabled = false;
        e.target.textContent = 'Install Extension';
      }
    };

    stage.querySelector('#extInstallUrlBtn').onclick = async () => {
      const url = stage.querySelector('#extUrlInput').value.trim();
      if (!url) return;
      try {
        const installed = await window.LumaApi.installUserscriptFromUrl(url);
        ctx.toast(`Installed "${installed.name}"`);
        renderExtensions(stage, ctx);
      } catch (err) {
        ctx.toast(`Install failed: ${err}`);
      }
    };

    stage.querySelector('#extLoadFolderBtn').onclick = () => stage.querySelector('#extFolderInput').click();
    stage.querySelector('#extFolderInput').onchange = async (e) => {
      const files = Array.from(e.target.files || []);
      if (!files.length) return;
      try {
        const byRelPath = new Map();
        let manifestFile = null;
        for (const f of files) {
          const rel = (f.webkitRelativePath || f.name).replace(/\\/g, '/');
          const parts = rel.split('/');
          const sub = parts.length > 1 ? parts.slice(1).join('/') : parts[0];
          byRelPath.set(sub, f);
          if (sub.toLowerCase() === 'manifest.json') manifestFile = f;
        }
        if (!manifestFile) {
          ctx.toast('No manifest.json found in selected extension folder');
          e.target.value = '';
          return;
        }
        const manifest = JSON.parse(await manifestFile.text());
        const extName = manifest.name || 'Chrome Extension';
        const extDesc = manifest.description || `Unpacked extension v${manifest.version || '1.0'}`;
        const csList = Array.isArray(manifest.content_scripts) ? manifest.content_scripts : [];
        if (!csList.length) {
          ctx.toast(`"${extName}" has no content_scripts (background-only Chrome APIs are not supported in WebView2)`);
          e.target.value = '';
          return;
        }
        let imported = 0;
        for (let i = 0; i < csList.length; i++) {
          const cs = csList[i];
          const matches = Array.isArray(cs.matches) && cs.matches.length ? cs.matches.join(', ') : '*';
          let jsBundle = '';
          let cssBundle = '';
          for (const jf of cs.js || []) {
            const clean = String(jf).replace(/^\/+/, '');
            const fileObj = byRelPath.get(clean);
            if (fileObj) jsBundle += `\n/* ${clean} */\n` + (await fileObj.text()) + '\n';
          }
          for (const cf of cs.css || []) {
            const clean = String(cf).replace(/^\/+/, '');
            const fileObj = byRelPath.get(clean);
            if (fileObj) cssBundle += `\n/* ${clean} */\n` + (await fileObj.text()) + '\n';
          }
          if (!jsBundle.trim() && !cssBundle.trim()) continue;
          await window.LumaApi.saveUserscript({
            id: '',
            name: csList.length > 1 ? `${extName} (${i + 1})` : extName,
            description: `${extDesc} [Chrome Extension Content Script]`,
            matchPattern: matches,
            css: cssBundle.trim(),
            code: jsBundle.trim(),
            enabled: true,
            builtIn: false,
          });
          imported++;
        }
        ctx.toast(imported ? `Loaded "${extName}" (${imported} script group${imported > 1 ? 's' : ''})` : 'No JS/CSS files resolved from manifest.json');
        renderExtensions(stage, ctx);
      } catch (err) {
        ctx.toast(`Extension load failed: ${err}`);
      }
      e.target.value = '';
    };

    stage.querySelectorAll('.ext-curated-btn').forEach((btn) => {
      btn.onclick = async () => {
        const ce = CURATED_EXTENSIONS.find((x) => x.id === btn.dataset.cid);
        if (!ce) return;
        await window.LumaApi.saveUserscript({
          id: '',
          name: ce.name,
          description: ce.description,
          matchPattern: ce.matchPattern,
          css: ce.css,
          code: ce.code,
          enabled: true,
          builtIn: false,
        });
        ctx.toast(`Installed "${ce.name}"`);
        renderExtensions(stage, ctx);
      };
    });

    stage.querySelectorAll('.ext-toggle').forEach((chk) => {
      chk.onchange = async () => {
        await window.LumaApi.toggleUserscript(chk.dataset.id, chk.checked);
        ctx.toast(chk.checked ? 'Enabled (reload open tabs to apply)' : 'Disabled');
      };
    });
    stage.querySelectorAll('.ext-edit').forEach((btn) => {
      btn.onclick = () => openEditor(scripts.find((x) => x.id === btn.dataset.id));
    });
    stage.querySelectorAll('.ext-del').forEach((btn) => {
      btn.onclick = async () => {
        await window.LumaApi.deleteUserscript(btn.dataset.id);
        renderExtensions(stage, ctx);
      };
    });
  }

  let cachedPasswordAudit = new Map();
  let clipboardClearTimer = null;

  async function renderPasswords(stage, ctx, searchQuery = '') {
    let currentQuery = String(searchQuery || '');
    let logins = [];
    let pwSeq = 0;
    let pwTimer = null;

    stage.innerHTML = `
      <div class="internal-shell">
        <div class="internal-head">
          <div>
            <h1>Passwords &amp; Logins</h1>
            <div style="color:var(--text-muted);font-size:12.5px;margin-top:4px">
              ${/Win/i.test(navigator.platform || navigator.userAgent || '')
                ? 'AES-256-GCM encrypted local vault (Windows OS DPAPI master-key protected) with domain-locked autofill &amp; zero-knowledge breach checks.'
                : 'AES-256-GCM encrypted local vault (0600 user-only local master key) with domain-locked autofill &amp; zero-knowledge breach checks.'}
            </div>
          </div>
          <div style="display:flex;gap:8px;flex-wrap:wrap">
            <input id="pwSearch" class="text-input" style="width:190px" placeholder="Search logins..." value="${esc(currentQuery)}" autocomplete="off" />
            <button id="pwCheckupBtn" class="primary-btn">Check for Leaks</button>
            <button id="pwAddBtn" class="ghost-btn">+ Add Login</button>
            <input id="pwCsvFile" type="file" accept=".csv,text/csv" class="hidden" />
            <button id="pwImportBtn" class="ghost-btn">Import Chrome CSV</button>
            <button id="pwExportBtn" class="ghost-btn">Export CSV</button>
          </div>
        </div>

        <div id="pwAuditSlot"></div>
        <div class="list-card" id="pwListCard"></div>
      </div>
    `;

    const auditSlot = stage.querySelector('#pwAuditSlot');
    const listCard = stage.querySelector('#pwListCard');

    const renderList = () => {
      const webTabs = (ctx.browserState.tabs || []).filter((t) => !String(t.url || '').startsWith('luma://'));

      if (!cachedPasswordAudit.size) {
        auditSlot.innerHTML = '';
      } else {
        let leaked = 0;
        let reused = 0;
        let weak = 0;
        for (const l of logins) {
          const a = cachedPasswordAudit.get(l.id);
          if (!a) continue;
          if (a.breachCount && a.breachCount > 0) leaked++;
          if (a.reusedCount > 1) reused++;
          if (a.weakness) weak++;
        }
        auditSlot.innerHTML = !leaked && !reused && !weak
          ? `<div class="settings-card" style="margin-bottom:14px;border-color:rgba(45,212,191,0.4)">
              <strong style="color:#2dd4bf">All checked passwords look safe</strong> — 0 known breaches, 0 reused, 0 weak passwords.
            </div>`
          : `<div class="settings-card" style="margin-bottom:14px;border-color:rgba(255,92,108,0.45)">
              <strong style="color:#ff6b7a">Password Checkup Alert:</strong>
              ${leaked ? `<span class="pill-badge" style="background:rgba(255,92,108,0.2);color:#ff6b7a">${leaked} leaked in data breaches</span> ` : ''}
              ${reused ? `<span class="pill-badge" style="background:rgba(245,158,11,0.2);color:#fbbf24">${reused} reused across sites</span> ` : ''}
              ${weak ? `<span class="pill-badge" style="background:rgba(245,158,11,0.2);color:#fbbf24">${weak} weak</span>` : ''}
            </div>`;
      }

      listCard.innerHTML = logins.length
        ? logins
            .map((l) => {
              const a = cachedPasswordAudit.get(l.id);
              let badges = '';
              if (a) {
                if (a.breachCount && a.breachCount > 0) {
                  badges += `<span class="pill-badge" style="background:rgba(255,92,108,0.22);color:#ff6b7a">Leaked in ${a.breachCount.toLocaleString()} breaches</span> `;
                } else if (a.breachCount === 0 && a.reusedCount <= 1 && !a.weakness) {
                  badges += `<span class="pill-badge" style="background:rgba(45,212,191,0.18);color:#2dd4bf">Safe</span> `;
                }
                if (a.reusedCount > 1) {
                  badges += `<span class="pill-badge" style="background:rgba(245,158,11,0.2);color:#fbbf24">Reused (${a.reusedCount}x)</span> `;
                }
                if (a.weakness) {
                  badges += `<span class="pill-badge" style="background:rgba(245,158,11,0.2);color:#fbbf24">${esc(a.weakness)}</span> `;
                }
              }
              return `
        <div class="list-row">
          <div class="list-main">
            <div class="list-title">${esc(l.name)} <span class="pill-badge">${esc(l.username || 'no username')}</span> ${badges}</div>
            <div class="list-sub">${esc(l.url)}${l.note ? ` • ${esc(l.note)}` : ''}</div>
            <div class="list-sub" style="margin-top:4px">
              Password: <code class="pw-val" data-id="${esc(l.id)}" data-shown="0">••••••••••••</code>
            </div>
          </div>
          <div class="list-actions" style="flex-wrap:wrap">
            <button class="ghost-btn small pw-toggle" data-id="${esc(l.id)}">Show</button>
            <button class="ghost-btn small pw-copy-u" data-id="${esc(l.id)}">Copy User</button>
            <button class="ghost-btn small pw-copy-p" data-id="${esc(l.id)}">Copy Pass</button>
            ${webTabs.length ? `<button class="ghost-btn small pw-fill" data-id="${esc(l.id)}">Autofill Tab</button>` : ''}
            <button class="ghost-btn small pw-open" data-url="${esc(l.url)}">Open</button>
            <button class="ghost-btn small pw-edit" data-id="${esc(l.id)}">Edit</button>
            <button class="ghost-btn small danger pw-del" data-id="${esc(l.id)}">Delete</button>
          </div>
        </div>`;
            })
            .join('')
        : `<div style="padding:36px;text-align:center;color:var(--text-muted)">
             ${currentQuery.trim() ? 'No matching saved logins.' : 'No saved logins yet.<br/>Export your Chrome logins from <code>chrome://password-manager/settings</code> and click <strong>Import Chrome CSV</strong> above.'}
           </div>`;
    };

    const fetchAndRender = async (q) => {
      const seq = ++pwSeq;
      const rows = await window.LumaApi.getLogins(q).catch(() => []);
      if (seq !== pwSeq || !stage.isConnected) return;
      logins = Array.isArray(rows) ? rows : [];
      renderList();
    };

    pageLifetime.signal.addEventListener('abort', () => clearTimeout(pwTimer));
    stage.querySelector('#pwSearch').addEventListener('input', (e) => {
      pwSeq++;
      currentQuery = e.target.value;
      clearTimeout(pwTimer);
      const val = currentQuery;
      pwTimer = setTimeout(() => fetchAndRender(val), 140);
    });

    stage.querySelector('#pwCheckupBtn').onclick = async (e) => {
      const btn = e.currentTarget;
      if (!logins.length) {
        ctx.toast('Add or import logins first to run a leak check');
        return;
      }
      btn.disabled = true;
      btn.textContent = 'Checking securely...';
      try {
        const res = await window.LumaApi.auditSavedLogins();
        cachedPasswordAudit = new Map(res.map((r) => [r.id, r]));
        const leakedCount = res.filter((r) => r.breachCount && r.breachCount > 0).length;
        ctx.toast(
          leakedCount
            ? `Checkup complete: ${leakedCount} password(s) found in data breaches!`
            : 'Checkup complete: 0 passwords found in known breaches'
        );
        renderList();
      } catch (err) {
        ctx.toast(`Leak check failed: ${err}`);
      } finally {
        btn.disabled = false;
        btn.textContent = 'Check for Leaks';
      }
    };

    const openLoginModal = (existing = null) => {
      ctx.openModal({
        title: existing ? 'Edit Login' : 'Add Saved Login',
        bodyHtml: `
          <input id="mPwName" class="text-input" placeholder="Site name (e.g. GitHub)" value="${esc(existing?.name || '')}" />
          <input id="mPwUrl" class="text-input" placeholder="Login URL (e.g. github.com/login)" value="${esc(existing?.url || '')}" />
          <input id="mPwUser" class="text-input" placeholder="Username or Email" value="${esc(existing?.username || '')}" />
          <input id="mPwPass" class="text-input" type="password" placeholder="Password" value="${esc(existing?.password || '')}" />
          <input id="mPwNote" class="text-input" placeholder="Optional note" value="${esc(existing?.note || '')}" />
        `,
        onSave: async (dlg) => {
          let url = dlg.querySelector('#mPwUrl').value.trim();
          const username = dlg.querySelector('#mPwUser').value.trim();
          const password = dlg.querySelector('#mPwPass').value;
          if (!url && !username) return 'Enter a website or username.';
          if (url && !/^([a-z]+:)?\/\//i.test(url)) url = 'https://' + url;
          await window.LumaApi.saveLogin({
            id: existing?.id || '',
            name: dlg.querySelector('#mPwName').value.trim(),
            url,
            username,
            password,
            note: dlg.querySelector('#mPwNote').value.trim(),
            createdAt: existing?.createdAt || 0,
            updatedAt: 0,
          });
          ctx.toast('Login encrypted & saved');
          await fetchAndRender(currentQuery);
        },
      });
    };

    stage.querySelector('#pwAddBtn').onclick = () => openLoginModal(null);
    stage.querySelector('#pwImportBtn').onclick = () => stage.querySelector('#pwCsvFile').click();
    stage.querySelector('#pwCsvFile').onchange = async (e) => {
      const f = e.target.files?.[0];
      if (!f) return;
      try {
        const csv = await f.text();
        const count = await window.LumaApi.importChromePasswordsCsv(csv);
        ctx.toast(`Encrypted & imported ${count} login(s)`);
        await fetchAndRender(currentQuery);
      } catch (err) {
        ctx.toast(`CSV import failed: ${err}`);
      }
      e.target.value = '';
    };
    stage.querySelector('#pwExportBtn').onclick = async () => {
      const csv = await window.LumaApi.exportLoginsCsv();
      const blob = new Blob([csv], { type: 'text/csv;charset=utf-8' });
      const a = document.createElement('a');
      a.href = URL.createObjectURL(blob);
      a.download = 'luma-passwords.csv';
      a.click();
      ctx.toast('Exported luma-passwords.csv');
    };

    listCard.addEventListener('click', async (e) => {
      const btn = e.target.closest('button');
      if (!btn) return;
      if (btn.classList.contains('pw-toggle')) {
        const item = logins.find((x) => x.id === btn.dataset.id);
        const codeEl = listCard.querySelector(`.pw-val[data-id="${CSS.escape(btn.dataset.id)}"]`);
        if (!item || !codeEl) return;
        const shown = codeEl.dataset.shown === '1';
        codeEl.textContent = shown ? '••••••••••••' : item.password;
        codeEl.dataset.shown = shown ? '0' : '1';
        btn.textContent = shown ? 'Show' : 'Hide';
      } else if (btn.classList.contains('pw-copy-u')) {
        const item = logins.find((x) => x.id === btn.dataset.id);
        if (item) {
          await copyText(ctx, item.username || '', 'Username copied');
        }
      } else if (btn.classList.contains('pw-copy-p')) {
        const item = logins.find((x) => x.id === btn.dataset.id);
        if (!item) return;
        const secret = item.password || '';
        if (!await copyText(ctx, secret, 'Password copied')) return;
        clearTimeout(clipboardClearTimer);
        clipboardClearTimer = setTimeout(async () => {
          try {
            const cur = await navigator.clipboard.readText().catch(() => null);
            if (cur === secret) {
              await navigator.clipboard.writeText('');
            }
          } catch (_) {}
        }, 30000);
      } else if (btn.classList.contains('pw-fill')) {
        const item = logins.find((x) => x.id === btn.dataset.id);
        if (!item) return;
        const webTabs = (ctx.browserState.tabs || []).filter((t) => !String(t.url || '').startsWith('luma://'));
        const host = window.LumaApi.hostOf(item.url);
        const target =
          webTabs.find((t) => host && window.LumaApi.hostOf(t.url).endsWith(host.replace(/^www\./, ''))) ||
          webTabs[webTabs.length - 1];
        if (!target) return;
        try {
          await window.LumaApi.autofillLoginInTab(target.id, item.id);
          await window.LumaApi.activateTab(target.id);
          ctx.toast(`Autofilled login in "${target.title}"`);
        } catch (err) {
          ctx.toast(String(err));
        }
      } else if (btn.classList.contains('pw-open')) {
        if (btn.dataset.url) ctx.createTab(btn.dataset.url, false);
      } else if (btn.classList.contains('pw-edit')) {
        openLoginModal(logins.find((x) => x.id === btn.dataset.id));
      } else if (btn.classList.contains('pw-del')) {
        await window.LumaApi.deleteLogin(btn.dataset.id);
        cachedPasswordAudit.delete(btn.dataset.id);
        ctx.toast('Login deleted');
        await fetchAndRender(currentQuery);
      }
    });

    await fetchAndRender(currentQuery);
  }

  function renderBlockedPage(stage, route, ctx) {
    const qStr = String(route || '').includes('?') ? String(route).split('?')[1] : '';
    const params = new URLSearchParams(qStr);
    const blockedUrl = params.get('url') || '';
    const kind = params.get('kind') || 'malware';
    const reason = params.get('reason') || 'This site has been flagged as dangerous by Luma Safe Browsing.';
    const headline =
      kind === 'phishing'
        ? 'Deceptive site ahead'
        : kind === 'malware'
          ? 'Dangerous malware site ahead'
          : 'Dangerous link blocked';

    stage.innerHTML = `
      <div style="min-height:100%;display:flex;align-items:center;justify-content:center;padding:32px;background:linear-gradient(155deg,#4c0b14 0%,#7f131f 55%,#3b0910 100%);color:#fff">
        <div style="max-width:640px;width:100%;background:rgba(15,10,14,0.42);border:1px solid rgba(255,140,150,0.32);border-radius:18px;padding:30px 32px;box-shadow:0 20px 50px rgba(0,0,0,0.45)">
          <div style="display:flex;align-items:center;gap:14px;margin-bottom:14px">
            <div style="width:44px;height:44px;border-radius:12px;background:rgba(255,92,108,0.22);display:flex;align-items:center;justify-content:center;font-size:24px;font-weight:800;color:#ff8a96">!</div>
            <div>
              <div style="font-size:11.5px;letter-spacing:0.08em;text-transform:uppercase;color:#ffb4bc;font-weight:700">Luma Safe Browsing</div>
              <h1 style="margin:2px 0 0;font-size:24px;color:#fff">${esc(headline)}</h1>
            </div>
          </div>
          <p style="margin:0 0 14px;font-size:14.5px;line-height:1.6;color:#ffe4e7">
            Attackers on the site you tried to visit may trick you into installing malicious software or stealing passwords, messages, or credit cards.
          </p>
          <div style="background:rgba(0,0,0,0.28);border-radius:10px;padding:12px 14px;font-size:13px;line-height:1.5;color:#ffd0d6;margin-bottom:20px;word-break:break-all">
            <div><strong>Blocked URL:</strong> ${esc(blockedUrl || 'Unknown')}</div>
            <div style="margin-top:4px"><strong>Reason:</strong> ${esc(reason)}</div>
          </div>
          <div style="display:flex;justify-content:space-between;align-items:center;flex-wrap:wrap;gap:12px">
            <button id="sbDetailsBtn" class="ghost-btn" style="color:#ffd6dc;border-color:rgba(255,255,255,0.22)">Details</button>
            <button id="sbBackSafetyBtn" class="primary-btn" style="background:#fff;color:#7f131f;font-weight:700;padding:10px 20px">Back to safety</button>
          </div>
          <div id="sbDetailsBox" class="hidden" style="margin-top:16px;padding-top:14px;border-top:1px solid rgba(255,255,255,0.16);font-size:12.5px;color:#ffd0d6;line-height:1.5">
            Luma checks sites against live malware (URLHaus) and phishing (Phishing Army) feeds plus URL spoofing heuristics. If you are certain this is a false positive and understand the risks, you can
            <a id="sbProceedUnsafe" href="#" style="color:#fff;text-decoration:underline;font-weight:600">visit this unsafe site anyway</a> (this session only).
          </div>
        </div>
      </div>
    `;

    stage.querySelector('#sbBackSafetyBtn').onclick = () => ctx.navigateActive('luma://newtab');
    stage.querySelector('#sbDetailsBtn').onclick = () => {
      stage.querySelector('#sbDetailsBox').classList.toggle('hidden');
    };
    const proceed = stage.querySelector('#sbProceedUnsafe');
    if (proceed) {
      proceed.onclick = async (e) => {
        e.preventDefault();
        const activeId = ctx.browserState.activeTabId;
        if (!activeId || !blockedUrl) return;
        await window.LumaApi.bypassSafeBrowsingOnce(activeId, blockedUrl);
      };
    }
  }

  async function renderFlowPage(stage, ctx) {
    const [initialStatus, items] = await Promise.all([
      window.LumaApi.getFlowStatus().catch(() => null),
      window.LumaApi.getFlowItems().catch(() => []),
    ]);

    stage.innerHTML = `
      <div class="internal-shell">
        <div class="internal-head">
          <div style="display:flex;align-items:center;gap:12px">
            <div class="flow-page-badge"><svg viewBox="0 -960 960 960" width="22" height="22" fill="currentColor" shape-rendering="geometricPrecision" style="flex-shrink:0;display:block"><path d="M220-477q0 63 23.5 109.5T307-287l30 21v-94q0-13 8.5-21.5T367-390q13 0 21.5 8.5T397-360v170q0 13-8.5 21.5T367-160H197q-13 0-21.5-8.5T167-190q0-13 8.5-21.5T197-220h100l-15-12q-64-51-93-111t-29-134q0-94 49.5-171.5T342-766q11-5 21 0t14 16q5 11 0 22.5T361-710q-64 34-102.5 96.5T220-477Zm520-6q0-48-23.5-97.5T655-668l-29-26v94q0 13-8.5 21.5T596-570q-13 0-21.5-8.5T566-600v-170q0-13 8.5-21.5T596-800h170q13 0 21.5 8.5T796-770q0 13-8.5 21.5T766-740H665l15 14q60 56 90 120t30 123q0 93-48 169.5T623-195q-11 6-22.5 1.5T584-210q-5-11 0-22.5t16-17.5q65-33 102.5-96T740-483Z"/></svg></div>
            <div>
              <h1 style="margin:0">Luma Flow</h1>
              <div style="color:var(--text-muted);font-size:12.5px;margin-top:3px">End-to-end encrypted Cloudflare Relay sync for links, notes, photos, and files.</div>
            </div>
          </div>
          <div style="display:flex;gap:8px">
            <button id="fpAttachBtn" class="ghost-btn">Upload File</button>
            <button id="fpClearBtn" class="ghost-btn danger">Clear Feed</button>
            <input id="fpFileInput" type="file" multiple class="hidden" />
          </div>
        </div>

        <div class="flow-full-grid">
          <div id="fpRelayCard" class="settings-card flow-pair-card"></div>

          <div class="flow-chat-panel">
            <div id="fpItems" class="flow-chat-scroll"></div>
            <div class="flow-chat-composer">
              <textarea id="fpText" class="textarea-input flow-chat-input" rows="1" placeholder="Message Luma Flow... (Enter to send, Shift+Enter for new line)"></textarea>
              <button id="fpSend" class="primary-btn">Send</button>
            </div>
          </div>
        </div>
      </div>
    `;

    const relayCard = stage.querySelector('#fpRelayCard');
    const itemsEl = stage.querySelector('#fpItems');

    function renderRelayCard(status) {
      if (!relayCard) return;
      const active = !!status?.cloudActive;
      const connected = !!status?.cloudConnected;
      const chipText = connected ? 'Cloud Live' : active ? 'Connecting...' : 'Not Configured';

      relayCard.innerHTML = `
        <div style="display:flex;align-items:center;justify-content:space-between;margin-bottom:10px">
          <h2 style="margin:0">Cloudflare Relay</h2>
          <span id="fpStatusChip" class="flow-status-chip ${connected ? 'live' : ''}">${chipText}</span>
        </div>

        <div class="flow-mode-banner ${active ? 'active' : ''}" style="margin-bottom:12px">
          <div style="text-align:left">
            <div style="font-size:11.5px;color:var(--text-muted);line-height:1.45">
              ${
                active
                  ? 'End-to-end AES-256-GCM encrypted. Scan the QR in iOS Safari and tap Share → Add to Home Screen — stays paired with no code needed.'
                  : 'Deploy the free Cloudflare Worker relay once, paste its HTTPS URL below, and scan the QR on iOS.'
              }
            </div>
            ${status?.cloudError ? `<div style="font-size:11px;color:var(--danger);margin-top:5px">${esc(status.cloudError)}</div>` : ''}
          </div>
          <div style="display:flex;gap:6px;margin-top:8px">
            <input id="fpCloudUrl" class="text-input" style="flex:1;font-size:11.5px;padding:6px 8px" placeholder="https://luma-flow-relay.<you>.workers.dev" value="${esc(status?.cloudRelayUrl || '')}" />
            <button id="fpCloudSaveBtn" class="primary-btn small">${active ? 'Update' : 'Connect'}</button>
          </div>
          <div style="display:flex;gap:6px;margin-top:6px">
            <button id="fpCloudDeployBtn" class="ghost-btn small" style="flex:1">1-Click Deploy (Free)</button>
            ${active ? `<button id="fpCloudOffBtn" class="ghost-btn small danger">Disconnect</button>` : ''}
          </div>
        </div>

        ${
          active && status?.pairUrl
            ? `
              <div class="flow-qr-frame">${status.qrSvg || ''}</div>
              <div class="flow-url-pill" style="margin-top:10px" title="${esc(status.pairUrl)}">${esc(status.pairUrl)}</div>
              <div style="display:flex;gap:6px;justify-content:center;margin-top:10px">
                <button id="fpCopyUrl" class="ghost-btn small" style="flex:1">Copy Link</button>
                <button id="fpRotateKey" class="ghost-btn small" style="flex:1" title="Generates a new E2EE room & key, disconnecting old devices">Rotate Key</button>
              </div>
            `
            : `<div style="font-size:12px;color:var(--text-muted);padding:16px 8px;line-height:1.5">Enter your Cloudflare Worker URL above to generate your permanent encrypted QR code.</div>`
        }
      `;

      const cloudSaveBtn = relayCard.querySelector('#fpCloudSaveBtn');
      if (cloudSaveBtn) {
        cloudSaveBtn.onclick = async () => {
          const val = (relayCard.querySelector('#fpCloudUrl')?.value || '').trim();
          cloudSaveBtn.disabled = true;
          try {
            const nextStatus = await window.LumaApi.setFlowCloudRelay(val);
            ctx.toast(val ? 'Cloudflare Relay connected — scan the QR in iOS Safari!' : 'Disconnected Cloudflare Relay');
            renderRelayCard(nextStatus);
          } catch (err) {
            ctx.toast(String(err));
            cloudSaveBtn.disabled = false;
          }
        };
      }
      const cloudOffBtn = relayCard.querySelector('#fpCloudOffBtn');
      if (cloudOffBtn) {
        cloudOffBtn.onclick = async () => {
          const nextStatus = await window.LumaApi.setFlowCloudRelay('');
          ctx.toast('Disconnected Cloudflare Relay');
          renderRelayCard(nextStatus);
        };
      }
      const cloudDeployBtn = relayCard.querySelector('#fpCloudDeployBtn');
      if (cloudDeployBtn) {
        cloudDeployBtn.onclick = () => {
          ctx.createTab('https:' + '//deploy.workers.cloudflare.com/?url=' + encodeURIComponent('https:' + '//github.com/tostiee32-rgb/Luma'), false);
        };
      }
      const copyBtn = relayCard.querySelector('#fpCopyUrl');
      if (copyBtn) {
        copyBtn.onclick = () => {
          if (status?.pairUrl) {
            copyText(ctx, status.pairUrl, 'Pairing link copied');
          }
        };
      }
      const rotateBtn = relayCard.querySelector('#fpRotateKey');
      if (rotateBtn) {
        rotateBtn.onclick = async () => {
          const nextStatus = await window.LumaApi.resetFlowCloudKey();
          ctx.toast('Generated new E2EE room key — re-scan QR on iOS');
          renderRelayCard(nextStatus);
        };
      }
    }

    renderRelayCard(initialStatus);
    ctx.renderFlowCards(itemsEl, items);

    const doSend = async () => {
      const ta = stage.querySelector('#fpText');
      const v = ta.value.trim();
      if (!v) return;
      ta.value = '';
      ta.style.height = 'auto';
      await window.LumaApi.sendFlowText(v, null);
      ta.focus();
    };
    stage.querySelector('#fpSend').onclick = doSend;
    stage.querySelector('#fpText').addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && !e.shiftKey) {
        e.preventDefault();
        doSend();
      }
    });
    stage.querySelector('#fpAttachBtn').onclick = () => stage.querySelector('#fpFileInput').click();
    stage.querySelector('#fpFileInput').onchange = async (e) => {
      const files = Array.from(e.target.files || []);
      e.target.value = '';
      for (const file of files) {
        try {
          if (file.size >= 4 * 1024 * 1024) {
            ctx.toast(`Sending ${file.name} (${fmtSize(file.size)})...`);
          }
          await window.LumaApi.sendFlowFile(file);
          if (file.size >= 4 * 1024 * 1024) {
            ctx.toast(`Sent ${file.name} to Flow`);
          }
        } catch (err) {
          ctx.toast(String(err || `Failed to send ${file.name}`));
        }
      }
    };
    stage.querySelector('#fpClearBtn').onclick = async () => {
      ctx.renderFlowCards(itemsEl, []);
      await window.LumaApi.clearFlowItems();
    };
  }

  window.LumaPages = { renderInternalPage, disposeInternalPage, upgradeSelects };
})();

(function () {
  const tauri = window.__TAURI__;
  const invoke = (cmd, args = {}) => tauri.core.invoke(cmd, args);
  const listen = (ev, cb) => tauri.event.listen(ev, cb);

  const esc = (s) =>
    String(s ?? '')
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');

  const ICON_SEARCH = '<svg viewBox="0 -960 960 960" width="16" height="16" fill="currentColor"><path d="M378-329q-108.16 0-183.08-75Q120-479 120-585t75-181q75-75 181.5-75t181 75Q632-691 632-584.85 632-542 618-502q-14 40-42 75l242 240q9 8.56 9 21.78T818-143q-9 9-22.22 9-13.22 0-21.78-9L533-384q-30 26-69.96 40.5Q423.08-329 378-329Zm-1-60q81.25 0 138.13-57.5Q572-504 572-585t-56.87-138.5Q458.25-781 377-781q-82.08 0-139.54 57.5Q180-666 180-585t57.46 138.5Q294.92-389 377-389Z"/></svg>';
  const ICON_GLOBE = '<svg viewBox="0 -960 960 960" width="16" height="16" fill="currentColor"><path d="M480-80q-83 0-156-31.5T197-197q-54-54-85.5-127T80-480q0-83 31.5-156T197-763q54-54 127-85.5T480-880q83 0 156 31.5T763-763q54 54 85.5 127T880-480q0 83-31.5 156T763-197q-54 54-127 85.5T480-80Z"/></svg>';
  const ICON_CLOCK = '<svg viewBox="0 -960 960 960" width="16" height="16" fill="currentColor"><path d="M480-120q-138 0-240.5-91.5T122-440h62q14 109 98.5 184.5T480-180q125 0 212.5-87.5T780-480q0-125-87.5-212.5T480-780q-72 0-136 33.5T238-654h106v60H140v-204h60v102q53-68 128.5-106T480-840q150 0 255 105t105 255q0 150-105 255T480-120Zm108-192L450-450v-210h60v185l120 120-42 43Z"/></svg>';
  const ICON_STAR = '<svg viewBox="0 -960 960 960" width="16" height="16" fill="currentColor"><path d="M480-269 294-157q-8 5-17 4.5t-16-5.5q-7-5-10.5-13t-1.5-18l49-212-164-143q-8-7-9.5-15.5t.5-16.5q2-8 9-13.5t17-6.5l217-19 84-200q4-9 12-13.5t16-4.5q8 0 16 4.5t12 13.5l84 200 217 19q10 1 17 6.5t9 13.5q2 8 .5 16.5T826-544L662-401l49 212q2 10-1.5 18T699-158q-7 5-16 5.5t-17-4.5L480-269Z"/></svg>';
  const ICON_TAB = '<svg viewBox="0 -960 960 960" width="16" height="16" fill="currentColor"><path d="M140-160q-24 0-42-18t-18-42v-520q0-24 18-42t42-18h680q24 0 42 18t18 42v520q0 24-18 42t-42 18H140Zm0-60h680v-380H520v-140H140v520Z"/></svg>';
  const ICON_BOLT = '<svg viewBox="0 -960 960 960" width="16" height="16" fill="currentColor"><path d="m393-165 279-335H492l36-286-253 366h154l-36 255Z"/></svg>';

  let currentItems = [];

  function iconFor(item) {
    if (item.favicon && item.favicon.startsWith('data:image/')) {
      return `<span class="omni-ico"><img src="${esc(item.favicon)}" alt="" /></span>`;
    }
    if (item.kind === 'search') return `<span class="omni-ico">${ICON_SEARCH}</span>`;
    if (item.kind === 'bang') return `<span class="omni-ico" style="color:var(--accent)">${ICON_BOLT}</span>`;
    if (item.kind === 'internal') return `<span class="omni-ico" style="color:var(--accent);font-weight:700;font-size:12px">V</span>`;
    if (item.kind === 'bookmark') return `<span class="omni-ico">${ICON_STAR}</span>`;
    if (item.kind === 'tab') return `<span class="omni-ico">${ICON_TAB}</span>`;
    if (item.kind === 'history') return `<span class="omni-ico">${ICON_CLOCK}</span>`;
    return `<span class="omni-ico">${ICON_GLOBE}</span>`;
  }

  function render(payload) {
    if (!payload) return;
    if (payload.theme) {
      let t = payload.theme;
      if (t === 'system') {
        t = window.matchMedia && window.matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
      }
      document.documentElement.dataset.theme = t;
    }
    if (payload.accentColor) {
      document.documentElement.style.setProperty('--accent', payload.accentColor);
    }

    currentItems = Array.isArray(payload.items) ? payload.items : [];
    const sel = typeof payload.selectedIdx === 'number' ? payload.selectedIdx : -1;
    const root = document.getElementById('omniList');
    root.innerHTML = currentItems
      .map(
        (s, i) => `
      <div class="omni-row ${i === sel ? 'selected' : ''}" data-idx="${i}">
        ${iconFor(s)}
        <div class="omni-text">
          <div class="omni-title">${esc(s.title)}</div>
          <div class="omni-sub">${esc(s.subtitle)}</div>
        </div>
        ${s.tabId ? `<span class="omni-tab-pill">Switch to tab</span>` : ''}
      </div>`
      )
      .join('');

    root.querySelectorAll('.omni-row').forEach((row) => {
      row.addEventListener('mousedown', (e) => {
        e.preventDefault();
        const idx = parseInt(row.dataset.idx, 10);
        const item = currentItems[idx];
        if (!item) return;
        invoke('pick_omnibox_suggestion', {
          url: item.url || '',
          tabId: item.tabId || null,
        }).catch(() => {});
      });
    });
  }

  async function boot() {
    await listen('omnibox:data', (ev) => render(ev.payload));
  }
  boot();
})();

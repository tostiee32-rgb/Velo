(function () {
  const tauri = window.__TAURI__;
  const invoke = (cmd, args = {}) => tauri.core.invoke(cmd, args);
  const listen = (ev, cb) => tauri.event.listen(ev, cb);
  const $ = (id) => document.getElementById(id);

  const MODES = [
    {
      name: 'No filtering',
      desc: 'All ad, tracker, and cosmetic filtering is paused on this site.',
    },
    {
      name: 'Basic',
      desc: 'Blocks ad network navigations & popups only (no page element removal).',
    },
    {
      name: 'Optimal',
      desc: 'Blocks ads, trackers, popups, and removes YouTube ad slots cleanly.',
    },
    {
      name: 'Complete',
      desc: 'Maximum protection: Optimal plus aggressive third-party ad container stripping.',
    },
  ];

  let state = null;
  let dirtyReload = false;

  function applyState(st) {
    if (!st) return;
    state = st;

    let theme = st.theme || 'dark';
    if (theme === 'system') {
      theme = window.matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
    }
    document.documentElement.setAttribute('data-theme', theme);
    if (st.accentColor) {
      document.documentElement.style.setProperty('--accent', st.accentColor);
    }

    const name = st.extName || 'uBlock Origin Lite';
    const isLite = name.toLowerCase().includes('lite');
    $('uboTitle').textContent = name;
    const fill = st.enabled ? '#800000' : '#666666';
    const innerMark = isLite
      ? '<rect x="33" y="57" width="62" height="12" rx="1.5" fill="#ffffff"/>'
      : '<path d="M31 44v26c0 10 6 16 15 16s15-6 15-16V44h-9v25c0 5-2.5 8-6 8s-6-3-6-8V44h-9zm51 0c-12 0-20 8.5-20 21s8 21 20 21 20-8.5 20-21-8-21-20-21zm0 9c6.5 0 10.5 5 10.5 12S88.5 77 82 77s-10.5-5-10.5-12S75.5 53 82 53z" fill="#ffffff"/>';
    const iconWrap = $('uboBrandIconWrap');
    if (iconWrap) {
      iconWrap.innerHTML = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 128" width="22" height="22" shape-rendering="geometricPrecision"><path d="M64 10C40 26 24 26 8 26c0 78 0 78 56 110 56-32 56-32 56-110-16 0-32 0-56-16z" transform="translate(0 -10) scale(1 0.94)" fill="${fill}" stroke="#ffffff" stroke-width="5" stroke-linejoin="round"/>${innerMark}</svg>`;
    }
    $('uboSub').textContent = st.enabled ? 'Extension enabled' : 'Extension paused';
    $('uboPowerBtn').classList.toggle('on', !!st.enabled);

    $('uboHost').textContent = st.isInternal || !st.host ? 'Velo Browser Page' : st.host;
    $('uboPageCount').textContent = Number(st.blockedOnPage || 0).toLocaleString();
    $('uboTotalCount').textContent = Number(st.totalBlocked || 0).toLocaleString();
    $('uboRulesPill').textContent = `${Number(st.rulesCount || 0).toLocaleString()} rules`;

    const mode = Math.max(0, Math.min(3, Number(st.filterMode ?? 2)));
    $('uboModeSlider').value = String(mode);
    $('uboSliderFill').style.width = `${(mode / 3) * 100}%`;

    const info = MODES[mode] || MODES[2];
    const badge = $('uboModeBadge');
    badge.textContent = info.name;
    badge.classList.toggle('mode-0', mode === 0);
    $('uboModeDesc').textContent = st.isInternal || !st.host
      ? 'Open any website to adjust per-site filtering mode.'
      : info.desc;

    $('uboModeSection').classList.toggle('disabled', !st.enabled || st.isInternal || !st.host);
    document.querySelectorAll('.ubo-stop-btn').forEach((btn) => {
      btn.classList.toggle('active', Number(btn.dataset.mode) === mode);
    });

    $('uboReloadBar').classList.toggle('hidden', !dirtyReload || st.isInternal);
  }

  async function changeMode(mode) {
    if (!state || state.isInternal || !state.host) return;
    const clamped = Math.max(0, Math.min(3, Number(mode)));
    dirtyReload = true;
    applyState({ ...state, filterMode: clamped });
    try {
      const next = await invoke('set_site_filter_mode', {
        extId: state.extId || null,
        host: state.host,
        mode: clamped,
        reloadTabId: null,
      });
      applyState(next);
    } catch (_) {}
  }

  function wire() {
    $('uboPowerBtn').addEventListener('click', async () => {
      if (!state) return;
      dirtyReload = false;
      const next = await invoke('toggle_ublock_global', {
        extId: state.extId || 'velo-shield',
        enabled: !state.enabled,
      }).catch(() => null);
      if (next) applyState(next);
    });

    $('uboModeSlider').addEventListener('input', (e) => {
      const m = Number(e.target.value);
      $('uboSliderFill').style.width = `${(m / 3) * 100}%`;
      const info = MODES[m] || MODES[2];
      $('uboModeBadge').textContent = info.name;
      $('uboModeBadge').classList.toggle('mode-0', m === 0);
      $('uboModeDesc').textContent = info.desc;
      document.querySelectorAll('.ubo-stop-btn').forEach((b) => {
        b.classList.toggle('active', Number(b.dataset.mode) === m);
      });
    });

    $('uboModeSlider').addEventListener('change', (e) => {
      changeMode(Number(e.target.value));
    });

    document.querySelectorAll('.ubo-stop-btn').forEach((btn) => {
      btn.addEventListener('click', () => changeMode(Number(btn.dataset.mode)));
    });

    const doReload = async () => {
      dirtyReload = false;
      $('uboReloadBar').classList.add('hidden');
      await invoke('reload_active_tab_from_popup').catch(() => {});
      await invoke('close_ublock_popup').catch(() => {});
    };

    $('uboApplyReloadBtn').addEventListener('click', doReload);
    $('uboReloadBtn').addEventListener('click', doReload);

    $('uboUpdateBtn').addEventListener('click', async () => {
      $('uboRulesPill').textContent = 'Updating lists...';
      try {
        const res = await invoke('refresh_shield_lists');
        if (res && typeof res.domainRulesCount === 'number') {
          $('uboRulesPill').textContent = `${res.domainRulesCount.toLocaleString()} rules`;
        }
      } catch (_) {
        $('uboRulesPill').textContent = 'Update failed';
      }
    });

    $('uboExtBtn').addEventListener('click', () => {
      invoke('open_internal_from_popup', { url: 'velo://extensions' }).catch(() => {});
    });

    $('uboSettingsBtn').addEventListener('click', () => {
      invoke('open_internal_from_popup', { url: 'velo://settings' }).catch(() => {});
    });

    window.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') {
        invoke('close_ublock_popup').catch(() => {});
      }
    });
  }

  async function init() {
    wire();
    await listen('popup:state', (ev) => {
      if (ev.payload) {
        if (state && ev.payload.host !== state.host) dirtyReload = false;
        applyState(ev.payload);
      }
    });
    const st = await invoke('get_ublock_popup_state', { extId: null }).catch(() => null);
    if (st) applyState(st);
  }

  init();
})();

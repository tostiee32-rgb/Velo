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
    const iconSrc = isLite
      ? (st.enabled ? 'assets/icons/ubol-on.png' : 'assets/icons/ubol-off.png')
      : (st.enabled ? 'assets/icons/ubo-on.png' : 'assets/icons/ubo-off.png');
    const iconWrap = $('uboBrandIconWrap');
    if (iconWrap) {
      iconWrap.innerHTML = `<img src="${iconSrc}" width="22" height="22" style="width:22px;height:22px;display:block;object-fit:contain" alt="" />`;
    }
    const isNative = !!st.isNativeWebview2;
    const verLabel = st.nativeVersion ? `v${st.nativeVersion}` : 'MV3';
    $('uboSub').textContent = isNative
      ? (st.enabled ? `Native WebView2 • ${verLabel}` : 'Extension paused')
      : (st.enabled ? 'Extension enabled' : 'Extension paused');
    $('uboPowerBtn').classList.toggle('on', !!st.enabled);

    $('uboHost').textContent = st.isInternal || !st.host ? 'Velo Browser Page' : st.host;
    const blockedWrap = document.querySelector('.ubo-blocked-inline');
    if (blockedWrap) {
      blockedWrap.classList.toggle('hidden', isNative);
    }
    $('uboPageCount').textContent = Number(st.blockedOnPage || 0).toLocaleString();
    $('uboTotalCount').textContent = Number(st.totalBlocked || 0).toLocaleString();
    $('uboRulesPill').textContent = isNative
      ? (st.enabled ? `Native MV3 (${verLabel})` : 'Paused')
      : `${Number(st.rulesCount || 0).toLocaleString()} rules`;

    const nativeSec = $('uboNativeSection');
    const modeSec = $('uboModeSection');
    if (nativeSec) {
      nativeSec.classList.toggle('hidden', !isNative);
      nativeSec.classList.toggle('disabled', !st.enabled);
    }
    if (modeSec) {
      modeSec.classList.toggle('hidden', isNative);
    }
    const nativeBadge = $('uboNativeVerBadge');
    if (nativeBadge) {
      nativeBadge.textContent = st.enabled ? verLabel : 'Paused';
      nativeBadge.classList.toggle('mode-0', !st.enabled);
    }
    const updBtn = $('uboUpdateBtn');
    if (updBtn) {
      updBtn.title = isNative ? 'Update uBlock Origin Lite CRX' : 'Update filter lists';
    }
    const settingsBtn = $('uboSettingsBtn');
    if (settingsBtn) {
      settingsBtn.title = isNative ? 'Open uBO Lite Dashboard' : 'Dashboard & Settings';
    }

    if (!isNative) {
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
    }

    $('uboReloadBar').classList.toggle('hidden', isNative || !dirtyReload || st.isInternal);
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

    const dashBtn = $('uboOpenDashboardBtn');
    if (dashBtn) {
      dashBtn.addEventListener('click', () => {
        invoke('open_ublock_dashboard').catch(() => {});
      });
    }

    $('uboUpdateBtn').addEventListener('click', async () => {
      if (state && state.isNativeWebview2) {
        $('uboRulesPill').textContent = 'Updating CRX...';
        try {
          const next = await invoke('update_native_ublock_lite');
          if (next) applyState(next);
        } catch (_) {
          $('uboRulesPill').textContent = 'Update failed';
        }
        return;
      }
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
      if (state && state.isNativeWebview2) {
        invoke('open_ublock_dashboard').catch(() => {});
        return;
      }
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

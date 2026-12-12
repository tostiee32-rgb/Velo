(function () {
  const tauri = window.__TAURI__;
  const invoke = (cmd, args = {}) => tauri.core.invoke(cmd, args);
  const listen = (ev, cb) => tauri.event.listen(ev, cb);
  const $ = (id) => document.getElementById(id);

  let st = { docked: false, width: 460, theme: 'dark', accentColor: '#3b82f6' };

  function applyState(next) {
    if (!next) return;
    st = { ...st, ...next };
    let theme = st.theme || 'dark';
    if (theme === 'system') {
      theme = window.matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
    }
    document.documentElement.setAttribute('data-theme', theme);
    if (st.accentColor) {
      document.documentElement.style.setProperty('--accent', st.accentColor);
    }
    const pill = $('gbModePill');
    if (pill) {
      pill.textContent = st.docked ? 'Split' : 'Overlay';
      pill.classList.toggle('docked', !!st.docked);
    }
    $('gbDockBtn')?.classList.toggle('active', !!st.docked);
    $('gbWidthBtn')?.classList.toggle('active', (st.width || 460) > 500);
  }

  $('gbDockBtn').addEventListener('click', async () => {
    const next = await invoke('toggle_gemini_docked').catch(() => null);
    if (next) applyState(next);
  });

  $('gbWidthBtn').addEventListener('click', async () => {
    const nextW = (st.width || 460) > 500 ? 450 : 580;
    const next = await invoke('set_gemini_width', { width: nextW }).catch(() => null);
    if (next) applyState(next);
  });

  $('gbReloadBtn').addEventListener('click', () => {
    invoke('reload_gemini_panel').catch(() => {});
  });

  $('gbTabBtn').addEventListener('click', () => {
    invoke('open_gemini_in_tab').catch(() => {});
  });

  $('gbCloseBtn').addEventListener('click', () => {
    invoke('set_gemini_panel_open', { open: false }).catch(() => {});
  });

  window.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') {
      invoke('set_gemini_panel_open', { open: false }).catch(() => {});
    }
  });

  async function init() {
    await listen('gemini:bar_state', (ev) => applyState(ev.payload));
    const initSt = await invoke('get_gemini_bar_state').catch(() => null);
    if (initSt) applyState(initSt);
  }

  init();
})();

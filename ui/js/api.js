(function () {
  const tauri = window.__TAURI__;
  const invoke = (cmd, args = {}) => {
    if (!tauri || !tauri.core || !tauri.core.invoke) {
      return Promise.reject(new Error('Tauri IPC unavailable'));
    }
    return tauri.core.invoke(cmd, args);
  };
  const listen = (event, handler) => {
    if (!tauri || !tauri.event || !tauri.event.listen) {
      return Promise.resolve(() => {});
    }
    return tauri.event.listen(event, handler);
  };

  function esc(str) {
    return String(str ?? '')
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;')
      .replace(/'/g, '&#39;');
  }

  function fmtSize(bytes) {
    if (!bytes) return '0 B';
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
    return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  }

  function searchPrompt(settings) {
    const engine = settings.searchEngines?.find(e => e.id === settings.defaultSearchEngine);
    return engine?.name ? `Search ${engine.name} or type a URL` : 'Search or type a URL';
  }

  function downloadProgress(active) {
    const received = Math.max(0, Number(active?.receivedBytes) || 0);
    const total = Number(active?.totalBytes) || 0;
    if (total <= 0) {
      const text = received ? `${fmtSize(received)} • Downloading...` : 'Downloading...';
      return { hasPct: false, pct: 0, text };
    }
    if (received >= total) {
      return { hasPct: true, pct: 100, text: `${fmtSize(total)} • Finishing...` };
    }
    const pct = Math.floor(received / total * 100);
    return { hasPct: true, pct, text: `${fmtSize(received)} / ${fmtSize(total)} • ${pct}%` };
  }

  function fmtTime(epochSec) {
    if (!epochSec) return '';
    const d = new Date(epochSec * 1000);
    const now = new Date();
    const sameDay = d.toDateString() === now.toDateString();
    return sameDay
      ? d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
      : d.toLocaleDateString([], { month: 'short', day: 'numeric' }) +
          ' ' +
          d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  }

  function hostOf(url) {
    try {
      return new URL(url).hostname.replace(/^www\./, '');
    } catch {
      return '';
    }
  }

  function fileToBase64(file) {
    return new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => {
        const res = String(reader.result || '');
        const idx = res.indexOf(',');
        resolve(idx >= 0 ? res.slice(idx + 1) : res);
      };
      reader.onerror = () => reject(reader.error || new Error('Read failed'));
      reader.readAsDataURL(file);
    });
  }

  async function sendFlowFile(file, onProgress) {
    const CHUNK_SIZE = 1536 * 1024; // 1.5 MB raw (~2 MB base64) per Tauri IPC call
    const total = Number(file.size || 0);
    const filename = file.name || 'file.bin';
    const uploadId = await invoke('begin_flow_file_upload', {
      filename,
      totalSize: total,
    });
    try {
      if (total === 0) {
        if (onProgress) onProgress(100);
        return await invoke('finish_flow_file_upload', { uploadId });
      }
      let offset = 0;
      while (offset < total) {
        const end = Math.min(total, offset + CHUNK_SIZE);
        const slice = file.slice(offset, end);
        const b64 = await fileToBase64(slice);
        await invoke('append_flow_file_chunk', { uploadId, dataBase64: b64 });
        offset = end;
        if (onProgress) {
          onProgress(Math.min(99, Math.round((offset / total) * 100)));
        }
      }
      const item = await invoke('finish_flow_file_upload', { uploadId });
      if (onProgress) onProgress(100);
      return item;
    } catch (err) {
      invoke('cancel_flow_file_upload', { uploadId }).catch(() => {});
      throw err;
    }
  }

  window.LumaApi = {
    invoke,
    listen,
    esc,
    fmtSize,
    downloadProgress,
    searchPrompt,
    fmtTime,
    hostOf,
    fileToBase64,

    getBrowserState: () => invoke('get_browser_state'),
    setLayoutInsets: (insets) => invoke('set_layout_insets', { insets }),
    getSystemStats: () => invoke('get_system_stats'),
    createTab: (url, incognito = false, activate = true, groupId = null) =>
      invoke('create_tab', { url, incognito, activate, groupId }),
    activateTab: (tabId) => invoke('activate_tab', { tabId }),
    navigateTab: (tabId, input) => invoke('navigate_tab', { tabId, input }),
    closeTab: (tabId) => invoke('close_tab', { tabId }),
    closeOtherTabs: (keepTabId) => invoke('close_other_tabs', { keepTabId }),
    closeTabsToRight: (tabId) => invoke('close_tabs_to_right', { tabId }),
    duplicateTab: (tabId) => invoke('duplicate_tab', { tabId }),
    reopenClosedTab: () => invoke('reopen_closed_tab'),
    reorderTab: (tabId, targetIndex) => invoke('reorder_tab', { tabId, targetIndex }),
    togglePinTab: (tabId) => invoke('toggle_pin_tab', { tabId }),
    toggleMuteTab: (tabId) => invoke('toggle_mute_tab', { tabId }),
    sleepTab: (tabId) => invoke('sleep_tab', { tabId }),
    sleepAllBackgroundTabs: () => invoke('sleep_all_background_tabs'),
    goBack: (tabId) => invoke('go_back', { tabId }),
    goForward: (tabId) => invoke('go_forward', { tabId }),
    reloadTab: (tabId) => invoke('reload_tab', { tabId }),
    stopTab: (tabId) => invoke('stop_tab', { tabId }),
    setTabZoom: (tabId, zoom) => invoke('set_tab_zoom', { tabId, zoom }),
    findInTab: (tabId, query, backwards = false) =>
      invoke('find_in_tab', { tabId, query, backwards }),
    printTab: (tabId) => invoke('print_tab', { tabId }),
    toggleDevtools: (tabId = null) => invoke('toggle_devtools', { tabId }),

    createTabGroup: (name, color, tabId = null) =>
      invoke('create_tab_group', { name, color, tabId }),
    updateTabGroup: (groupId, opts = {}) => invoke('update_tab_group', { groupId, ...opts }),
    deleteTabGroup: (groupId) => invoke('delete_tab_group', { groupId }),
    assignTabGroup: (tabId, groupId) => invoke('assign_tab_group', { tabId, groupId }),

    getOmniboxSuggestions: (query, includeRemote = true) =>
      invoke('get_omnibox_suggestions', { query, includeRemote }),

    getSettings: () => invoke('get_settings'),
    updateSettings: (settings) => invoke('update_settings', { settings }),
    resetSettings: () => invoke('reset_settings'),

    getHistory: (query = '', limit = 250) => invoke('get_history', { query, limit }),
    deleteHistoryEntry: (id) => invoke('delete_history_entry', { id }),
    clearBrowsingData: (range, clearHistory = true, clearDownloads = false) =>
      invoke('clear_browsing_data', { range, clearHistory, clearDownloads }),

    getBookmarks: () => invoke('get_bookmarks'),
    addBookmark: (title, url, folder = 'Bookmarks Bar') =>
      invoke('add_bookmark', { title, url, folder }),
    updateBookmark: (id, title, url, folder) =>
      invoke('update_bookmark', { id, title, url, folder }),
    deleteBookmark: (id) => invoke('delete_bookmark', { id }),
    deleteBookmarkByUrl: (url) => invoke('delete_bookmark_by_url', { url }),
    importBookmarksHtml: (html) => invoke('import_bookmarks_html', { html }),
    exportBookmarksHtml: () => invoke('export_bookmarks_html'),

    getDownloads: () => invoke('get_downloads'),
    clearDownloads: () => invoke('clear_downloads'),
    openPath: (path, revealParent = false) => invoke('open_path', { path, revealParent }),
    openOrRedownload: (id) => invoke('open_or_redownload', { id }),


    getUserscripts: () => invoke('get_userscripts'),
    saveUserscript: (script) => invoke('save_userscript', { script }),
    toggleUserscript: (id, enabled) => invoke('toggle_userscript', { id, enabled }),
    deleteUserscript: (id) => invoke('delete_userscript', { id }),

    getFlowStatus: () => invoke('get_flow_status'),
    resetFlowCloudKey: () => invoke('reset_flow_cloud_key'),
    getFlowItems: () => invoke('get_flow_items'),
    sendFlowText: (content, title = null) => invoke('send_flow_text', { content, title }),
    sendFlowFileBase64: (filename, dataBase64) =>
      invoke('send_flow_file_base64', { filename, dataBase64 }),
    beginFlowFileUpload: (filename, totalSize) =>
      invoke('begin_flow_file_upload', { filename, totalSize }),
    appendFlowFileChunk: (uploadId, dataBase64) =>
      invoke('append_flow_file_chunk', { uploadId, dataBase64 }),
    finishFlowFileUpload: (uploadId) =>
      invoke('finish_flow_file_upload', { uploadId }),
    cancelFlowFileUpload: (uploadId) =>
      invoke('cancel_flow_file_upload', { uploadId }),
    sendFlowFile,
    downloadFlowItem: (id) => invoke('download_flow_item', { id }),
    getFlowFileDataUrl: (id) => invoke('get_flow_file_data_url', { id }),
    togglePinFlowItem: (id) => invoke('toggle_pin_flow_item', { id }),
    deleteFlowItem: (id) => invoke('delete_flow_item', { id }),
    clearFlowItems: () => invoke('clear_flow_items'),

    windowMinimize: () => invoke('window_minimize'),
    windowToggleMaximize: () => invoke('window_toggle_maximize'),
    windowStartDrag: () => invoke('window_start_drag'),
    windowToggleFullscreen: () => invoke('window_toggle_fullscreen'),
    windowClose: () => invoke('window_close'),

    getLogins: (query = '') => invoke('get_logins', { query }),
    saveLogin: (login) => invoke('save_login', { login }),
    deleteLogin: (id) => invoke('delete_login', { id }),
    importChromePasswordsCsv: (csv) => invoke('import_chrome_passwords_csv', { csv }),
    exportLoginsCsv: () => invoke('export_logins_csv'),
    autofillLoginInTab: (tabId, loginId) =>
      invoke('autofill_login_in_tab', { tabId, loginId }),
    auditSavedLogins: () => invoke('audit_saved_logins'),
    getSafeBrowsingStatus: () => invoke('get_safe_browsing_status'),
    refreshSafeBrowsingFeeds: () => invoke('refresh_safe_browsing_feeds'),
    bypassSafeBrowsingOnce: (tabId, url) => invoke('bypass_safe_browsing_once', { tabId, url }),

    importChromeLocalData: (importBookmarks = true, importHistory = true) =>
      invoke('import_chrome_local_data', { importBookmarks, importHistory }),
    importChromeBookmarksJson: (json) => invoke('import_chrome_bookmarks_json', { json }),
    installUserscriptFromUrl: (url) => invoke('install_userscript_from_url', { url }),
    focusChromeUi: () => invoke('focus_chrome_ui'),
    setSearchBarFocused: (focused) => invoke('set_search_bar_focused', { focused: !!focused }),
    ensureGeminiPanel: () => invoke('ensure_gemini_panel'),
    reloadGeminiPanel: () => invoke('reload_gemini_panel'),
    installChromeWebstoreExtension: (urlOrId) =>
      invoke('install_chrome_webstore_extension', { urlOrId }),
    clearBookmarksFolder: (folder = 'Bookmarks Bar') =>
      invoke('clear_bookmarks_folder', { folder }),
    sendActivePageToGemini: (promptPrefix = null, autoSend = false) =>
      invoke('send_active_page_to_gemini', { promptPrefix, autoSend }),
    showChromeMenu: (x, y) => invoke('show_chrome_menu', { x, y }),
    showSiteSecurityMenu: (x, y) => invoke('show_site_security_menu', { x, y }),
    showDownloadsMenu: (x, y, forceOpen = false) => invoke('show_downloads_menu', { x, y, forceOpen }),
    showFlowMenu: (x, y) => invoke('show_flow_menu', { x, y }),
    showExtensionsMenu: (x, y) => invoke('show_extensions_menu', { x, y }),
    showSingleExtensionMenu: (extId, x, y) => invoke('show_single_extension_menu', { extId, x, y }),
    showTabContextMenu: (tabId, x, y) => invoke('show_tab_context_menu', { tabId, x, y }),
    openUblockPopup: (extId, anchorRight, anchorBottom) =>
      invoke('open_ublock_popup', { extId, anchorRight, anchorBottom }),
    setGeminiPanelOpen: (open) => invoke('set_gemini_panel_open', { open }),
    toggleGeminiDocked: () => invoke('toggle_gemini_docked'),
    setGeminiWidth: (width) => invoke('set_gemini_width', { width }),
    openGeminiInTab: () => invoke('open_gemini_in_tab'),
    getGeminiBarState: () => invoke('get_gemini_bar_state'),
    getCachedFavicons: (hosts) => invoke('get_cached_favicons', { hosts }),
    getDefaultBrowserStatus: () => invoke('get_default_browser_status'),
    setAsDefaultBrowser: () => invoke('set_as_default_browser'),
    setFlowCloudRelay: (relayUrl) => invoke('set_flow_cloud_relay', { relayUrl }),
    showOmniboxPopup: (x, y, width, items, selectedIdx) =>
      invoke('show_omnibox_popup', { x, y, width, items, selectedIdx }),
    closeOmniboxPopup: () => invoke('close_omnibox_popup'),
    getGoogleAccounts: () => invoke('get_google_accounts'),
    showGoogleAccountMenu: (x, y) => invoke('show_google_account_menu', { x, y }),
    cancelDownload: (id) => invoke('cancel_download', { id }),
    forceCloseApp: () => invoke('force_close_app'),
  };
})();

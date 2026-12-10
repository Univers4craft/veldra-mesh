/**
 * Access to the Rust service. In the app, goes through Tauri. Served by a
 * Docker or NAS server (web page, `data-web`), goes through that server. Opened
 * in a plain browser (interface preview), the page uses a fake in-memory
 * service, loaded only in that case.
 */
const tauri = window.__TAURI__?.core;

let backend = tauri ? { call: (cmd, args) => tauri.invoke(cmd, args) } : null;
/** Web page of a Docker or NAS server (marked by the server). */
export const WEB = !tauri && document.documentElement.dataset.web === '1';
/** Settings sections that only concern the PC: hidden on the web page. */
export const WEB_HIDDEN_SETTINGS = WEB ? ['s-compte', 's-serveur', 's-vpn', 's-cles'] : [];

async function getBackend() {
    if (!backend && WEB) {
        const { webBackend } = await import('./web/backend.js');
        backend = webBackend;
    }
    if (!backend) {
        const { previewBackend } = await import('./preview.js');
        backend = previewBackend;
    }
    return backend;
}

/** Client response when the service does not answer (it is then restarted). */
export const SERVICE_DOWN = 'Le service Veldra redémarre…';
/** Catalogue search too long (see `proxy::catalogue_search`). */
export const SERVICE_BUSY = 'Le catalogue est très occupé…';
const RETRY_MS = 2500;
const RETRIES = 12;

/**
 * Call to the service. If it is stopped, the client restarts it right away: we
 * then wait for it to come back (30 s at most) instead of showing an error,
 * so that the catalogue and the rest keep responding.
 */
async function call(command, args = {}) {
    const b = await getBackend();
    for (let attempt = 0; ; attempt += 1) {
        try {
            return await b.call(command, args);
        } catch (err) {
            if (err !== SERVICE_DOWN || attempt >= RETRIES) throw err;
            await new Promise((resolve) => { setTimeout(resolve, RETRY_MS); });
        }
    }
}

/** A single attempt: the caller handles the waiting itself (catalogue grid). */
async function callOnce(command, args = {}) {
    const b = await getBackend();
    return b.call(command, args);
}

export const api = {
    authState: () => call('auth_state'),
    checkPseudo: (pseudo) => call('check_pseudo', { pseudo }),
    register: (pseudo, password, acceptTerms) => call('register', { pseudo, password, acceptTerms }),
    login: (pseudo, password, remember) => call('login', { pseudo, password, remember }),
    logout: () => call('logout'),
    networkStatus: () => call('network_status'),

    accountInfo: () => call('account_info'),
    renamePseudo: (newPseudo, password) => call('rename_pseudo', { newPseudo, password }),
    changePassword: (current, newPassword) => call('change_password', { current, newPassword }),
    setRemember: (enabled) => call('set_remember', { enabled }),
    deleteAccount: (password) => call('delete_account', { password }),
    backupExport: (accountPassword, backupPassword, display) => call('backup_export', { accountPassword, backupPassword, display }),
    backupPick: () => call('backup_pick'),
    backupRestore: (path, password, parts) => call('backup_restore', { path, password, parts }),

    catalogueSearch: (query) => call('catalogue_search', { query }),
    catalogueStep: (id) => call('catalogue_step', { id }),
    /** Catalogue grid: `wait` (service overloaded → error, no fallback) or `fallback` (read from disk). */
    catalogueSearchOnce: (query) => callOnce('catalogue_search', { query }),
    catalogueStepOnce: (id) => callOnce('catalogue_step', { id }),
    catalogueRemoteSearch: (query) => call('catalogue_remote_search', { query }),
    catalogueListing: (id) => call('catalogue_listing', { id }),
    catalogueCopies: (id) => call('catalogue_copies', { id }),
    catalogueListingRecheck: (id, auto = false) => call('catalogue_listing_recheck', { id, auto }),
    catalogueTorrent: (hash) => call('catalogue_torrent', { hash }),
    catalogueImage: (id) => call('catalogue_image', { id }),
    trailerOpen: (id, lang) => call('trailer_open', { id, lang }),

    shopList: (form, q) => call('shop_list', { form: form ?? null, q: q ?? null }),
    shopPreview: (id) => call('shop_preview', { id }),
    shopInstall: (id) => call('shop_install', { id }),
    shopAuto: (id, auto) => call('shop_auto', { id, auto }),
    shopUninstall: (id) => call('shop_uninstall', { id }),
    shopHide: (id, hidden) => call('shop_hide', { id, hidden }),
    shopHideAuthor: (key, hidden) => call('shop_hide_author', { key, hidden }),
    shopScreenshots: (id) => call('shop_screenshots', { id }),
    shopPublish: (payload) => call('shop_publish', { payload }),
    shopInstalled: () => call('shop_installed'),
    pluginsList: () => call('plugins_list'),
    pluginTestLoad: (packageB64) => call('plugin_test_load', { packageB64 }),
    pluginTestRemove: () => call('plugin_test_remove'),
    saveTextFile: (name, text) => call('save_text_file', { name, text }),
    catalogueSources: () => call('catalogue_sources'),
    catalogueImport: (source = null) => call('catalogue_import', { source }),
    catalogueEnrich: (source = null) => call('catalogue_enrich', { source }),
    catalogueProposals: () => call('catalogue_proposals'),
    catalogueMasked: () => call('catalogue_masked'),
    catalogueMask: (publisher, name) => call('catalogue_mask', { publisher, name }),
    catalogueUnmask: (publisher) => call('catalogue_unmask', { publisher }),
    channels: () => call('channels_list'),
    channelFollow: (publisher, name) => call('channel_follow', { publisher, name }),
    channelUnfollow: (publisher) => call('channel_unfollow', { publisher }),
    channelNotify: (publisher, on) => call('channel_notify', { publisher, on }),
    channelsSeen: (publisher) => call('channels_seen', { publisher: publisher ?? null }),
    stats: (days) => call('stats', { days }),
    library: () => call('library_get'),
    librarySet: (config) => call('library_set', { config }),
    libraryPreview: (config) => call('library_preview', { config }),
    libraryOrganizeAll: () => call('library_organize_all'),
    libraryTestServer: () => call('library_test_server'),
    alerts: () => call('alerts_list'),
    alertAdd: (a) => call('alert_add', { words: a.words, category: a.category || null, quality: a.quality || null, publishers: a.publishers }),
    alertUpdate: (id, a) => call('alert_update', { id, words: a.words, category: a.category || null, quality: a.quality || null, publishers: a.publishers }),
    alertRemove: (id) => call('alert_remove', { id }),
    alertsSeen: (id) => call('alerts_seen', { id: id ?? null }),
    shares: () => call('shares_list'),
    shareTorrents: (path) => call('shares_torrents', { path }),
    shareTorrentPrivate: (path) => call('shares_torrent_private', { path }),
    shareFolders: (path) => call('shares_folders', { path }),
    shareAnalyse: (path, fresh = false) => call('shares_analyse', { path, fresh }),
    shareAssociate: (path, torrents) => call('shares_associate', { path, torrents }),
    seedbox: () => call('seedbox_get'),
    seedboxSave: (config) => call('seedbox_save', config),
    seedboxForget: () => call('seedbox_forget'),
    seedboxStatus: () => call('seedbox_status'),
    seedboxSend: (magnet) => call('seedbox_send', { magnet }),
    destination: () => call('destination_get'),
    destinationSave: (config) => call('destination_save', config),
    clientTest: () => call('client_test'),
    clientSend: (magnet) => call('client_send', { magnet }),
    openMagnet: (magnet) => call('open_magnet', { magnet }),
    seedboxPublish: (hash, pseudo, category = null) => call('seedbox_publish', { hash, pseudo, category }),
    seedboxUnpublish: (hash) => call('seedbox_unpublish', { hash }),

    torrents: () => call('torrents_list'),
    torrentsHealth: () => call('torrents_health'),
    torrentAdd: (magnet) => call('torrent_add', { magnet }),
    torrentFile: (magnet) => call('torrent_file', { magnet }),
    torrentContents: (magnet) => call('torrent_contents', { magnet }),
    torrentAction: (id, action) => call('torrent_action', { id, action }),
    torrentSeedTime: (id, days, until) => call('torrent_seed_time', { id, days: days ?? null, until: until ?? null }),
    torrentFiles: (id) => call('torrent_files', { id }),
    subtitlesSearch: (query, lang) => call('subtitles_search', { query, lang }),
    subtitlesDownload: (fileId) => call('subtitles_download', { fileId }),
    torrentDetail: (id) => call('torrent_detail', { id }),
    torrentTrackers: (id) => call('torrent_trackers', { id }),
    torrentTrackersAdd: (id, urls) => call('torrent_trackers_add', { id, urls }),
    torrentTrackersRemove: (id, url) => call('torrent_trackers_remove', { id, url }),
    torrentTrackersCheck: (id) => call('torrent_trackers_check', { id }),
    tvList: () => call('tv_list'),
    tvSearch: () => call('tv_search'),
    tvSend: (tv, torrent, index, compat = null) => call('tv_send', { tv, torrent, index, compat }),
    compatStatus: (id, index, lang, start = false) => call('compat_status', { id, index, lang, start }),
    ffmpegStatus: (install = false) => call('ffmpeg_status', { install }),
    tvControl: (tv, action) => call('tv_control', { tv, action }),
    /** Address of a downloaded file for the closed viewer. */
    /** `compat`: sound language of the playable copy prepared by FFmpeg. */
    mediaUrl: async (id, index, compat = null) => {
        const tail = compat ? `/compat/${compat}` : '';
        if (tauri) return `${navigator.userAgent.includes('Windows') ? 'http://media.localhost/' : 'media://localhost/'}${id}/${index}${tail}`;
        return (await getBackend()).mediaUrl(id, index, compat);
    },

    settings: () => call('settings_get'),
    saveSettings: (settings) => call('settings_put', { settings }),
    torznab: () => call('torznab_get'),
    torznabRenewKey: () => call('torznab_renew_key'),
    torznabSetLan: (lan) => call('torznab_set_lan', { lan }),
    serverConnections: () => call('server_get'),
    serverSave: (config) => call('server_save', { config }),
    serverDelete: (id) => call('server_delete', { id }),
    serverConnect: (id) => call('server_connect', { id }),
    serverDisconnect: () => call('server_disconnect'),
    serverTrust: () => call('server_trust'),
    serverFirewall: (ports) => call('server_firewall', { ports }),
    serverInstall: () => call('server_install'),
    serverUninstall: (withData) => call('server_uninstall', { withData }),
    serverJob: () => call('server_job'),
    serverState: () => call('server_state'),
    serverConfig: (config) => call('server_config', { config }),
    serverLog: () => call('server_log'),
    serverAction: (action) => call('server_action', { action }),
    serverTorznab: (action) => call('server_torznab', { action }),
    serverPreparedToken: () => call('server_prepared_token'),
    serverFind: () => call('server_find'),
    serverAdopt: (host) => call('server_adopt', { host }),
    serverSaveText: (name, content) => call('server_save_text', { name, content }),
    serverWebAccount: (password) => call('server_web_account', { password }),
    serverWebPage: (active, access) => call('server_web_page', { active, access }),
    serverWebOpen: () => call('server_web_open'),
    serverAlerts: () => call('server_alerts'),
    serverAlertsSave: (prefs) => call('server_alerts_save', { prefs }),
    serverKeyInfo: () => call('server_key_info'),
    serverKeySave: (password) => call('server_key_save', { password }),
    serverKeyRestore: (password, copy) => call('server_key_restore', { password, copy }),
    vpnStatus: () => call('vpn_status'),
    vpnWireguardImport: (path) => call('vpn_wireguard_import', { path }),
    vpnWireguardRemove: (name) => call('vpn_wireguard_remove', { name }),
    openWireguardDownload: () => call('open_wireguard_download'),
    pickFolder: () => call('pick_folder'),
    pickTorrentFile: () => call('pick_torrent_file'),
    pickTorrentFiles: () => call('pick_torrent_files'),
    pickFile: () => call('pick_file'),
    makerStatus: () => call('maker_status'),
    makerStart: (path, trackers) => call('maker_start', { path, trackers }),
    openFolder: (path) => call('open_folder', { path }),
    setAutostart: (enabled) => call('set_autostart', { enabled }),
    restartService: () => call('service_restart'),
    firewallState: () => call('firewall_state'),
    firewallAllow: () => call('firewall_allow'),

    interfacePrefs: () => call('interface_get'),
    saveInterfacePrefs: (prefs) => call('interface_set', { prefs }),

    messagingHeartbeat: (online) => call('messaging_heartbeat', { online }),
    messagingPeople: () => call('messaging_people'),
    meshRelays: () => call('mesh_relays'),
    chatMessages: () => call('chat_messages'),
    chatSend: (text, replyTo, attachment) => call('chat_send', { text, replyTo, attachment }),
    directMessages: (after) => call('direct_messages', { after }),
    directForget: (rows) => call('direct_forget', { rows }),
    creatorWrite: (text, images) => call('creator_write', { text, images }),
    creatorInbox: () => call('creator_inbox'),
    directSend: (to, text, replyTo, attachment) => call('direct_send', { to, text, replyTo, attachment }),
    torrentPreview: (data) => call('torrent_preview', { data }),
    listingChat: (id) => call('listing_chat', { id }),
    listingChatSend: (id, text, replyTo) => call('listing_chat_send', { id, text, replyTo }),
    chatHidden: () => call('chat_hidden'),
    chatHide: (user, pseudo) => call('chat_hide', { user, pseudo }),
    chatUnhide: (user) => call('chat_unhide', { user }),

    apiKeys: () => call('api_keys'),
    setApiKey: (id, value) => call('api_key_set', { id, value }),
    testApiKey: (id) => call('api_key_test', { id }),
    keyHelperOpen: (provider, texts) => call('key_helper_open', { provider, texts }),

    scanStatus: () => call('scan_status'),
    rescanStatus: () => call('rescan_status'),
    rescanStart: () => call('rescan_start'),
    rescanCancel: () => call('rescan_cancel'),
    updatePending: () => call('update_pending'),
    updateRestart: () => call('update_restart'),
    weather: (city, language) => call('weather', { city, language }),
    calendarMonth: (month, sources, country, language) => call('calendar_month', { month, sources: sources.join(','), country, language }),
    calendarSave: (event) => call('calendar_save', { event }),
    calendarDelete: (id) => call('calendar_delete', { id }),
    updateStatus: () => call('update_status'),
    updateCheck: () => call('update_check'),
    updateSetSource: (source) => call('update_set_source', { source }),
    updateSetCreator: (key) => call('update_set_creator', { key }),
    updateForgetCreator: () => call('update_forget_creator'),
    updateSetAuto: (auto) => call('update_set_auto', { auto }),
    updateInstall: () => call('update_install'),
    updateCountersign: () => call('update_countersign'),
    appRestart: () => call('app_restart'),

    notifications: () => call('notifications'),
    notificationsRead: () => call('notifications_read'),
    notificationsRemove: (id = null) => call('notifications_remove', { id }),
    /** Link of the system notification that opened the window (once). */
    notifLinkTake: () => call('notif_link_take'),
    follows: () => call('follows_list'),
    followAdd: (work, title) => call('follow_add', { work, title }),
    followSet: (work, quality, auto) => call('follow_set', { work, quality, auto }),
    followRemove: (work) => call('follow_remove', { work }),
    followsSeen: () => call('follows_seen'),
    followsSeasons: () => call('follows_seasons'),
    followBackdrop: (work) => call('follow_backdrop', { work }),
    fullscreenMode: (on) => call('fullscreen_mode', { on }),
    fullscreenLeave: () => call('fullscreen_leave'),
    fullscreenEnter: () => call('fullscreen_enter'),
    goals: () => call('goals_get'),
    goalsSet: (rules) => call('goals_set', { rules }),
    goalSet: (id, target) => call('goal_set', { id, target }),
    duplicates: () => call('duplicates'),
    duplicatesOf: (id) => call('duplicates_of', { id }),
    wishes: () => call('wishes_list'),
    wishesSearch: (query) => call('wishes_search', { query }),
    wishAdd: (kind, tmdb, pseudo) => call('wish_add', { kind, tmdb, pseudo }),
    wishWithdraw: (work) => call('wish_withdraw', { work }),
    listingReviews: (id) => call('listing_reviews', { id }),
    listingReviewWrite: (id, rating, text, pseudo) => call('listing_review_write', { id, rating, text, pseudo }),
    listingReviewWithdraw: (id) => call('listing_review_withdraw', { id }),
};

/** Listens to an event sent by the app (nothing in the preview). */
export function onAppEvent(name, handler) {
    window.__TAURI__?.event?.listen(name, (event) => handler(event.payload));
}

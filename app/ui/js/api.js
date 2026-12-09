/**
 * Accès au service Rust. Dans l'application, passe par Tauri. Servie par un
 * serveur Docker ou NAS (page web, `data-web`), passe par ce serveur. Ouverte
 * dans un simple navigateur (aperçu de l'interface), la page utilise un faux
 * service en mémoire, chargé seulement dans ce cas.
 */
const tauri = window.__TAURI__?.core;

let backend = tauri ? { call: (cmd, args) => tauri.invoke(cmd, args) } : null;
/** Page web d'un serveur Docker ou NAS (marquée par le serveur). */
export const WEB = !tauri && document.documentElement.dataset.web === '1';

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

/** Réponse du client quand le service ne répond pas (il est alors relancé). */
export const SERVICE_DOWN = 'Le service Veldra redémarre…';
/** Recherche du catalogue trop longue (voir `proxy::catalogue_search`). */
export const SERVICE_BUSY = 'Le catalogue est très occupé…';
const RETRY_MS = 2500;
const RETRIES = 12;

/**
 * Appel au service. S'il est arrêté, le client le relance aussitôt : on
 * attend alors qu'il revienne (30 s au plus) au lieu d'afficher une erreur,
 * pour que le catalogue et le reste continuent de répondre.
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

/** Un seul essai : l'appelant gère lui-même l'attente (grille du catalogue). */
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
    catalogueStep: (id) => call('catalogue_etape', { id }),
    /** Grille du catalogue : `attendre` (service débordé → erreur, pas de bascule) ou `secours` (lecture du disque). */
    catalogueSearchOnce: (query) => callOnce('catalogue_search', { query }),
    catalogueStepOnce: (id) => callOnce('catalogue_etape', { id }),
    catalogueRemoteSearch: (query) => call('catalogue_remote_search', { query }),
    catalogueFiche: (id) => call('catalogue_fiche', { id }),
    catalogueCopies: (id) => call('catalogue_copies', { id }),
    catalogueFicheRecheck: (id, auto = false) => call('catalogue_fiche_recheck', { id, auto }),
    catalogueTorrent: (hash) => call('catalogue_torrent', { hash }),
    catalogueImage: (id) => call('catalogue_image', { id }),
    trailerOpen: (id, lang) => call('trailer_open', { id, lang }),

    boutiqueList: (form, q) => call('boutique_list', { form: form ?? null, q: q ?? null }),
    boutiquePreview: (id) => call('boutique_preview', { id }),
    boutiqueInstall: (id) => call('boutique_install', { id }),
    boutiqueAuto: (id, auto) => call('boutique_auto', { id, auto }),
    boutiqueUninstall: (id) => call('boutique_uninstall', { id }),
    boutiqueHide: (id, hidden) => call('boutique_hide', { id, hidden }),
    boutiqueHideAuthor: (key, hidden) => call('boutique_hide_author', { key, hidden }),
    boutiqueCaptures: (id) => call('boutique_captures', { id }),
    boutiquePublish: (payload) => call('boutique_publish', { payload }),
    boutiqueInstalled: () => call('boutique_installed'),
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
    /** Adresse d'un fichier téléchargé pour la visionneuse close. */
    /** `compat` : langue du son de la copie lisible préparée par FFmpeg. */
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
    serveurConnections: () => call('serveur_get'),
    serveurSave: (config) => call('serveur_save', { config }),
    serveurDelete: (id) => call('serveur_delete', { id }),
    serveurConnect: (id) => call('serveur_connect', { id }),
    serveurDisconnect: () => call('serveur_disconnect'),
    serveurTrust: () => call('serveur_trust'),
    serveurFirewall: (ports) => call('serveur_firewall', { ports }),
    serveurInstall: () => call('serveur_install'),
    serveurUninstall: (withData) => call('serveur_uninstall', { withData }),
    serveurJob: () => call('serveur_job'),
    serveurState: () => call('serveur_state'),
    serveurConfig: (config) => call('serveur_config', { config }),
    serveurJournal: () => call('serveur_journal'),
    serveurAction: (action) => call('serveur_action', { action }),
    serveurTorznab: (action) => call('serveur_torznab', { action }),
    serveurPreparedToken: () => call('serveur_prepared_token'),
    serveurFind: () => call('serveur_find'),
    serveurAdopt: (host) => call('serveur_adopt', { host }),
    serveurSaveText: (name, content) => call('serveur_save_text', { name, content }),
    serveurWebAccount: (password) => call('serveur_web_account', { password }),
    serveurWebPage: (active, acces) => call('serveur_web_page', { active, acces }),
    serveurWebOpen: () => call('serveur_web_open'),
    serveurAlerts: () => call('serveur_alerts'),
    serveurAlertsSave: (prefs) => call('serveur_alerts_save', { prefs }),
    serveurKeyInfo: () => call('serveur_key_info'),
    serveurKeySave: (password) => call('serveur_key_save', { password }),
    serveurKeyRestore: (password, copy) => call('serveur_key_restore', { password, copy }),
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
    ficheChat: (id) => call('fiche_chat', { id }),
    ficheChatSend: (id, text, replyTo) => call('fiche_chat_send', { id, text, replyTo }),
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
    updateStatus: () => call('maj_status'),
    updateCheck: () => call('maj_check'),
    updateSetSource: (source) => call('maj_set_source', { source }),
    updateSetCreator: (key) => call('maj_set_creator', { key }),
    updateForgetCreator: () => call('maj_forget_creator'),
    updateSetAuto: (auto) => call('maj_set_auto', { auto }),
    updateInstall: () => call('maj_install'),
    updateCountersign: () => call('maj_countersign'),
    appRestart: () => call('app_restart'),

    notifications: () => call('notifications'),
    notificationsRead: () => call('notifications_read'),
    notificationsRemove: (id = null) => call('notifications_remove', { id }),
    /** Lien de la notification du système qui a ouvert la fenêtre (une fois). */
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
    ficheReviews: (id) => call('fiche_reviews', { id }),
    ficheReviewWrite: (id, rating, text, pseudo) => call('fiche_review_write', { id, rating, text, pseudo }),
    ficheReviewWithdraw: (id) => call('fiche_review_withdraw', { id }),
};

/** Écoute un évènement envoyé par l'application (rien dans l'aperçu). */
export function onAppEvent(name, handler) {
    window.__TAURI__?.event?.listen(name, (event) => handler(event.payload));
}

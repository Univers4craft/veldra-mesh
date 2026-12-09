/**
 * Page web d'un serveur Docker ou NAS : la même interface que
 * l'application, mais chaque commande passe par le serveur web du relais
 * (même adresse, port 47821), qui la relaie à son service.
 *
 * Connexion : le compte de l'application (pseudo et mot de passe), repris
 * tout seul par le serveur. Le mot de passe ne quitte pas ce navigateur :
 * il sert à calculer une preuve pour le défi tiré par le serveur.
 * Les commandes propres au PC (dossiers, fenêtres, messagerie, compte…)
 * répondent « pas disponible sur la page web ».
 */
import { fromHex, hex, hmac, pbkdf2, utf8 } from './pbkdf2.js';

const UNAVAILABLE = 'Pas disponible sur la page web du serveur : utilisez l\'application.';
const PREFS_KEY = 'veldra.web.interface';
const enc = encodeURIComponent;
let server = { compte: null, connecte: false, nom: '' };

async function http(method, path, body) {
    const resp = await fetch(path, {
        method,
        credentials: 'same-origin',
        headers: body === undefined ? {} : { 'Content-Type': 'application/json' },
        body: body === undefined ? undefined : JSON.stringify(body),
    });
    const text = await resp.text();
    let value = null;
    try {
        value = text ? JSON.parse(text) : null;
    } catch {
        value = text;
    }
    // Session expirée en cours d'usage (pas les appels faits avant la connexion).
    if (resp.status === 401 && path.startsWith('/v1/') && server.connecte) {
        server.connecte = false;
        window.dispatchEvent(new CustomEvent('veldra:web-expired'));
    }
    if (!resp.ok) throw (value && value.error) || `Erreur ${resp.status}`;
    return value;
}

const get = (path) => http('GET', path);
const post = (path, body) => http('POST', path, body);
const put = (path, body) => http('PUT', path, body);
const del = (path) => http('DELETE', path);

function session() {
    return server.connecte && server.compte ? { pseudo: server.compte.pseudo, fingerprint: server.compte.fingerprint } : null;
}

async function refresh() {
    server = await get('/web/etat');
    return server;
}

async function login({ pseudo, password, remember }) {
    const { salt, iterations, challenge } = await get('/web/defi');
    const key = await pbkdf2(utf8(password), fromHex(salt), iterations);
    const proof = hex(hmac(key, utf8(challenge)));
    const reply = await post('/web/connexion', { pseudo, challenge, proof, remember: !!remember });
    await refresh();
    document.documentElement.dispatchEvent(new CustomEvent('veldra:web-shown'));
    return reply;
}

/** Commande → appel au service du serveur. */
const commands = {
    auth_state: async () => {
        await refresh();
        const profiles = server.compte ? [{ pseudo: server.compte.pseudo, fingerprint: server.compte.fingerprint }] : [];
        return { session: session(), profiles };
    },
    login,
    logout: async () => {
        await post('/web/deconnexion');
        await refresh();
        document.documentElement.dispatchEvent(new CustomEvent('veldra:web-shown'));
    },
    account_info: async () => ({ ...session(), web: true }),
    interface_get: () => {
        try {
            const saved = JSON.parse(localStorage.getItem(PREFS_KEY));
            if (saved) return saved;
        } catch { /* rien d'enregistré */ }
        // Première visite : langue du navigateur, sans passer par le choix de région.
        const lang = (navigator.language || 'fr').slice(0, 2);
        return { continent: 'europe', locale: ['fr', 'en', 'es', 'de', 'it', 'pt'].includes(lang) ? lang : 'en' };
    },
    interface_set: ({ prefs }) => {
        try {
            localStorage.setItem(PREFS_KEY, JSON.stringify(prefs));
        } catch { /* stockage indisponible */ }
        return prefs;
    },
    network_status: () => get('/v1/status'),
    notif_link_take: () => null,
    update_pending: () => ({ pending: false }),

    catalogue_search: ({ query }) => post('/v1/catalogue/search', query),
    catalogue_etape: ({ id }) => get(`/v1/catalogue/etape/${enc(id)}`),
    catalogue_remote_search: ({ query }) => post('/v1/catalogue/recherche-distante', query),
    catalogue_fiche: ({ id }) => get(`/v1/catalogue/fiche/${enc(id)}`),
    catalogue_copies: ({ id }) => get(`/v1/catalogue/fiche/${enc(id)}/copies`),
    catalogue_fiche_recheck: ({ id, auto }) => post(`/v1/catalogue/fiche/${enc(id)}/sante`, { auto: !!auto }),
    catalogue_torrent: ({ hash }) => get(`/v1/catalogue/torrent/${enc(hash)}`),
    catalogue_image: ({ id }) => (/^[0-9a-f]{32}$/i.test(id) ? get(`/v1/catalogue/image/${id}`) : { image_hex: null }),
    catalogue_sources: () => get('/v1/catalogue/sources'),
    catalogue_import: ({ source }) => post('/v1/catalogue/import', source ? { source } : undefined),
    catalogue_enrich: ({ source }) => post('/v1/catalogue/enrich', { source: source ?? null }),
    catalogue_proposals: () => get('/v1/catalogue/proposals'),
    catalogue_masked: () => get('/v1/catalogue/masques'),
    catalogue_mask: ({ publisher, name }) => post('/v1/catalogue/masques', { publisher: publisher.toLowerCase(), name }),
    catalogue_unmask: ({ publisher }) => del(`/v1/catalogue/masques/${enc(publisher.toLowerCase())}`),
    channels_list: () => get('/v1/chaines'),
    channel_follow: ({ publisher, name }) => post('/v1/chaines', { publisher: publisher.toLowerCase(), name }),
    channel_unfollow: ({ publisher }) => del(`/v1/chaines/${enc(publisher.toLowerCase())}`),
    channel_notify: ({ publisher, on }) => post(`/v1/chaines/${enc(publisher.toLowerCase())}/prevenir`, { on }),
    channels_seen: ({ publisher }) => post('/v1/chaines/vues', { publisher: publisher ?? null }),
    stats: ({ days }) => get(`/v1/statistiques?jours=${Math.min(days, 400)}`),
    library_get: () => get('/v1/rangement'),
    library_set: ({ config }) => put('/v1/rangement', config),
    library_preview: ({ config }) => post('/v1/rangement/apercu', config),
    library_organize_all: () => post('/v1/rangement/ranger-tout'),
    library_test_server: () => post('/v1/rangement/serveur'),
    alerts_list: () => get('/v1/alertes'),
    alert_add: (a) => post('/v1/alertes', a),
    alert_update: ({ id, ...a }) => put(`/v1/alertes/${id}`, a),
    alert_remove: ({ id }) => del(`/v1/alertes/${id}`),
    alerts_seen: ({ id }) => post('/v1/alertes/vues', { id: id ?? null }),
    shares_list: () => get('/v1/shares'),
    shares_torrents: ({ path }) => post('/v1/shares/torrents', { path }),
    shares_torrent_private: ({ path }) => post('/v1/shares/torrent-prive', { path }),
    shares_folders: ({ path }) => post('/v1/shares/sous-dossiers', { path }),
    shares_analyse: ({ path, fresh }) => post('/v1/shares/analyse', { path, fresh }),
    shares_associate: ({ path, torrents }) => post('/v1/shares/associer', { path, torrents }),
    torrents_list: () => get('/v1/torrents'),
    torrents_health: () => get('/v1/torrents/etat'),
    torrent_add: ({ magnet }) => post('/v1/torrents', { magnet }),
    torrent_contents: ({ magnet }) => post('/v1/torrents/contenu', { magnet }),
    torrent_action: ({ id, action }) => post(`/v1/torrents/${enc(id)}/${enc(action)}`),
    torrent_seed_time: ({ id, days, until }) => post(`/v1/torrents/${enc(id)}/duree`, { days, until }),
    torrent_files: ({ id }) => get(`/v1/torrents/${enc(id)}/fichiers`),
    torrent_detail: ({ id }) => get(`/v1/torrents/${enc(id)}/sante`),
    settings_get: () => get('/v1/settings'),
    settings_put: ({ settings }) => put('/v1/settings', settings),
    vpn_status: () => get('/v1/vpn'),
    service_restart: () => post('/v1/restart'),
    maj_status: () => get('/v1/maj'),
    maj_check: () => post('/v1/maj/verifier'),
    maj_install: () => post('/v1/maj/installer'),
    maj_set_source: ({ source }) => put('/v1/maj/source', { source }),
    maj_set_auto: ({ auto }) => put('/v1/maj/source', { auto }),
    scan_status: () => get('/v1/scan'),
    rescan_status: () => get('/v1/catalogue/rescan'),
    rescan_start: () => post('/v1/catalogue/rescan', {}),
    rescan_cancel: () => post('/v1/catalogue/rescan/annuler'),
    calendar_month: ({ month, sources, country, language }) => get(`/v1/calendrier?mois=${enc(month)}&sources=${enc(sources)}&pays=${enc(country ?? '')}&langue=${enc(language ?? '')}`),
    calendar_save: ({ event }) => post('/v1/calendrier/evenements', event),
    calendar_delete: ({ id }) => del(`/v1/calendrier/evenements/${enc(id)}`),
    subtitles_search: ({ query, lang }) => post('/v1/sous-titres/recherche', { query, lang }),
    notifications: () => get('/v1/notifications'),
    notifications_read: () => post('/v1/notifications/lues'),
    notifications_remove: ({ id }) => (id == null ? del('/v1/notifications') : del(`/v1/notifications/${id}`)),
    follows_list: () => get('/v1/suivis'),
    goals_get: () => get('/v1/objectifs'),
    goals_set: ({ rules }) => put('/v1/objectifs', rules),
    duplicates: () => get('/v1/doublons'),
    wishes_list: () => get('/v1/demandes'),
    // Ce que la page web ne fait pas, sans message d'erreur.
    messaging_heartbeat: () => null,
    // Annuaire et relais vus par le serveur (lecture seule : la page web
    // n'annonce personne, faute de la clé de l'application).
    messaging_people: () => get('/v1/messagerie/annuaire'),
    mesh_relays: () => get('/v1/maillage/relais'),
    chat_messages: () => [],
    direct_messages: () => [],
    plugins_list: () => [],
    // Page web : pare-feu du serveur inconnu ici (consigne générale seulement).
    firewall_state: () => ({ kind: 'inconnu', active: false }),
    torznab_get: () => get('/v1/torznab'),
    serveur_get: () => ({ configured: false, web: true }),
    serveur_job: () => ({ job: null }),
};

export const webBackend = {
    async call(command, args = {}) {
        const run = commands[command];
        if (!run) throw UNAVAILABLE;
        return run(args);
    },
};

/** Nom du serveur et pseudo, pour le bandeau de la page. */
export function webServer() {
    return server;
}

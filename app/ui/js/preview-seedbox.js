/**
 * Faux service de l'aperçu : seedbox (réglage en mémoire, torrents inventés)
 * et Réglages › Torznab.
 */
const GB = 1024 ** 3;
const MB = 1024 ** 2;
const params = new URLSearchParams(location.search);
// `?seedbox=oui` : seedbox déjà configurée ; `?ou=client|seedbox|demander|systeme` : réglage « Où télécharger ».
let seedbox = params.get('seedbox') === 'oui'
    ? { configured: true, kind: 'qbittorrent', url: 'https://box.exemple.net/qbittorrent/', username: 'alice', has_password: true }
    : { configured: false };
const ou = params.get('ou');
let destination = {
    mode: ou === 'systeme' ? 'client' : (ou ?? 'veldra'),
    client: ou === 'systeme'
        ? { software: 'utorrent', how: 'systeme', url: '', username: '', has_password: false, configured: false }
        : ou === 'client'
            ? { software: 'qbittorrent', how: 'webui', url: 'http://127.0.0.1:8080/', username: 'admin', has_password: true, configured: true, last_ok: true }
            : { software: 'qbittorrent', how: 'webui', url: '', username: '', has_password: false, configured: false },
};
const torrents = [
    { hash: 'a1', name: 'Big.Buck.Bunny.2008.1080p', size: 0.9 * GB, progress: 1, down_bps: 0, up_bps: 1.2 * MB, ratio: 3.42, state: 'partage' },
    { hash: 'a2', name: 'Sintel.2010.2160p', size: 4.6 * GB, progress: 0.63, down_bps: 18 * MB, up_bps: 2.1 * MB, ratio: 0.21, state: 'telechargement' },
    { hash: 'a3', name: 'Night.of.the.Living.Dead.1968', size: 1.4 * GB, progress: 1, down_bps: 0, up_bps: 0, ratio: 1.05, state: 'pause' },
];

export const seedboxCommands = {
    destination_get: () => destination,
    destination_save: ({ mode, client }) => {
        if (mode) destination = { ...destination, mode };
        if (client) {
            const next = { ...destination.client, ...client };
            if (client.url !== undefined) {
                if (client.url && !/^https?:\/\/./.test(client.url)) throw "L'adresse doit commencer par http:// ou https://.";
                next.has_password = Boolean(client.password) || destination.client.has_password;
                next.configured = Boolean(client.url);
                next.last_ok = false;
                delete next.password;
            }
            destination = { ...destination, client: next };
        }
        return destination;
    },
    client_test: () => {
        if (!destination.client.configured) throw "Indiquez d'abord l'adresse de l'interface web.";
        destination.client.last_ok = true;
        return { ok: true };
    },
    client_send: () => ({ sent: true }),
    open_magnet: () => ({ opened: true }),
    seedbox_get: () => seedbox,
    seedbox_save: ({ kind, url, username, password }) => {
        if (!/^https?:\/\/./.test(url)) throw "L'adresse doit commencer par http:// ou https://.";
        seedbox = { configured: true, kind, url: url.endsWith('/') ? url : `${url}/`, username, has_password: Boolean(password) || seedbox.has_password };
        return seedbox;
    },
    seedbox_forget: () => { seedbox = { configured: false }; return seedbox; },
    seedbox_status: () => {
        if (!seedbox.configured) throw "Aucune seedbox n'est configurée.";
        return { down_bps: 18 * MB, up_bps: 3.3 * MB, free_bytes: 412 * GB, uploaded: 2.4 * 1024 * GB, downloaded: 1.1 * 1024 * GB, ratio: 2.18, torrents };
    },
    seedbox_publish: ({ hash }) => {
        const x = torrents.find((t) => t.hash === hash);
        if (!x) throw "Ce torrent n'est plus sur la seedbox.";
        if (x.progress < 1) throw "Ce torrent n'est pas encore complet sur la seedbox : publiez-le une fois téléchargé en entier.";
        x.published = true;
        return { published: true, id: hash, title: x.name.replace(/\./g, ' ').replace(/ (\d{4}).*$/, '') };
    },
    seedbox_unpublish: ({ hash }) => {
        const x = torrents.find((t) => t.hash === hash);
        if (x) x.published = false;
        return { removed: true };
    },
    seedbox_send: ({ magnet }) => {
        if (!/^magnet:\?/.test(magnet)) throw "Ce n'est pas un lien magnet valide.";
        const name = new URLSearchParams(magnet.split('?')[1]).get('dn') ?? 'Nouveau torrent';
        torrents.unshift({ hash: String(Date.now()), name, size: 0, progress: 0, down_bps: 0, up_bps: 0, ratio: 0, state: 'attente' });
        return { sent: true };
    },
};

const randomKey = () => Array.from({ length: 32 }, () => '0123456789abcdef'[Math.floor(Math.random() * 16)]).join('');
let torznab = { key: randomKey(), url: 'http://127.0.0.1:47811/torznab', api_path: '/api', lan: false, lan_open: false, lan_port: 47818, lan_urls: [], lan_error: null };

export const torznabCommands = {
    torznab_get: () => torznab,
    torznab_renew_key: () => { torznab = { ...torznab, key: randomKey() }; return torznab; },
    torznab_set_lan: ({ lan }) => {
        torznab = { ...torznab, lan, lan_open: lan, lan_urls: lan ? ['http://192.168.1.20:47818/torznab'] : [] };
        return torznab;
    },
};

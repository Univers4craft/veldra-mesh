/**
 * Faux service de l'aperçu : Réglages › Serveur (relais en mémoire).
 */
const GB = 1024 ** 3;
const NOW = Math.floor(Date.now() / 1000);
const params = new URLSearchParams(location.search);
// `?serveur=vide` : aucune connexion ; `?serveur=docker` : le NAS est piloté ;
// `?serveur=nouveau` : le VPS est joint mais le relais n'y est pas installé.
const scenario = params.get('serveur');
/** Connexions enregistrées de l'aperçu : un VPS, un NAS, un Raspberry. */
let connections = scenario === 'vide' ? [] : [
    { id: 'c1', name: 'VPS OVH', type: 'linux', kind: 'ssh', host: '51.38.120.7', port: 22, username: 'damien', auth: 'password', has_secret: true, last_ok: NOW - 2 * 3600, installed: scenario !== 'nouveau', fingerprint: 'SHA256:3pW8m0bVq0dS6g9Jx1n4oX2kq3m7Yt9b0uFQ0sJ8r2c' },
    { id: 'c2', name: 'NAS du salon', type: 'nas', kind: 'direct', host: '192.168.1.20', port: 47820, username: '', auth: 'password', has_secret: true, last_ok: NOW - 3 * 86400, installed: true },
    { id: 'c3', name: 'Raspberry', type: 'linux', kind: 'ssh', host: '192.168.1.42', port: 22, username: 'pi', auth: 'key', has_secret: true, last_ok: null, installed: false },
];
let activeId = scenario === 'vide' ? null : scenario === 'docker' ? 'c2' : 'c1';
let nextId = 4;
const activeConn = () => connections.find((c) => c.id === activeId) ?? null;
let server = activeConn();
const listJson = () => ({ connections: connections.map((c) => ({ ...c })), active: activeId, job });
let installed = Boolean(server?.installed);
// `?pageweb=public|reseau|tunnel` : page web déjà allumée avec cet accès.
const webScenario = params.get('pageweb');
let web = webScenario ? { active: true, acces: webScenario } : null;
let active = true;
let job = null;
let relayConfig = {
    cache_limit_mb: 20 * 1024, upload_limit_kib: 0, keep_adult: false, archive_org: true, peers: true,
    refresh: 'semaine', custom: [], veille: { active: true, every_hours: 3, seed_between: true },
    maj: { auto: true, nuit: true }, ressources: { profil: 'petit', memoire_mo: 512, coeurs: 1, torrents: 3, connexions: 60 }, upnp: false, fiche_port: 47812, torrent_port: 47813, dht_port: 47814,
};
let torznab = {
    key: '5f0c2e9a7b14d8e36a90c1f2b4d7e815', url: 'http://127.0.0.1:47811/torznab', api_path: '/api', local_port: 47811,
    lan: false, lan_open: false, lan_port: 47811, lan_urls: [], lan_error: null,
};
const tzUrls = () => ['http://100.87.41.12:47811/torznab', 'http://172.17.0.1:47811/torznab'];
const docker = () => server?.kind === 'direct';
const test = () => (docker()
    ? { system: 'Docker', machine: 'linux-aarch64', user: '', fingerprint: '', installed: true }
    : {
        system: 'Debian GNU/Linux 12 (bookworm)', machine: 'Linux x86_64', user: server.username,
        fingerprint: 'SHA256:3pW8m0bVq0dS6g9Jx1n4oX2kq3m7Yt9b0uFQ0sJ8r2c', installed,
    });


function runJob(kind, steps, done) {
    job = { kind, running: true, ok: false, steps: [], sent: 0, total: 0, error: null };
    let i = 0;
    const tick = () => {
        if (kind === 'installation' && job.total === 0) job.total = 48 * 1024 * 1024;
        if (job.sent < job.total) {
            job.sent = Math.min(job.total, job.sent + 12 * 1024 * 1024);
        } else if (i < steps.length) {
            job.steps.push(steps[i]);
            i += 1;
        } else {
            job.running = false;
            job.ok = true;
            done();
            return;
        }
        setTimeout(tick, 400);
    };
    job.steps.push('Connexion au serveur…');
    setTimeout(tick, 400);
    return { job };
}

export const serveurCommands = {
    serveur_get: () => listJson(),
    serveur_save: ({ config }) => {
        if (!config.host) throw 'Adresse du serveur invalide.';
        const fields = {
            name: config.name || config.host, type: config.type, kind: config.kind || 'ssh', host: config.host, port: config.port,
            username: config.username ?? '', auth: config.auth ?? 'password', has_secret: true,
        };
        const old = connections.find((c) => c.id === config.id);
        if (old) Object.assign(old, fields);
        else connections.push({ id: `c${nextId++}`, last_ok: null, installed: fields.kind === 'direct', ...fields });
        return listJson();
    },
    serveur_delete: ({ id }) => {
        connections = connections.filter((c) => c.id !== id);
        if (activeId === id) activeId = null;
        server = activeConn();
        return listJson();
    },
    serveur_connect: ({ id }) => {
        activeId = id;
        server = activeConn();
        installed = Boolean(server?.installed);
        server.last_ok = Math.floor(Date.now() / 1000);
        return test();
    },
    serveur_disconnect: () => { activeId = null; server = null; return listJson(); },
    serveur_trust: () => test(),
    serveur_install: () => runJob('installation', [
        'Serveur linux-x86_64 joint.', 'Envoi du service Veldra Mesh…', 'Installation en mode utilisateur',
        'Version 3614893a1b2c vérifiée sur ce serveur', 'Fichiers installés dans ~/.local/share/veldra-relais',
        'Service veldra-relais démarré', 'Relais installé et démarré.',
    ], () => { installed = true; active = true; if (server) server.installed = true; }),
    serveur_uninstall: () => runJob('desinstallation', ['Relais désinstallé'], () => { installed = false; }),
    serveur_job: () => ({ job }),
    serveur_state: () => {
        if (!installed) return { installed: false };
        return {
            installed: true, mode: docker() ? 'docker' : 'utilisateur', service: active ? 'active' : 'inactive',
            folders: docker() ? [{ name: 'Films', path: '/partages/Films' }, { name: 'Musique', path: '/partages/Musique' }] : undefined,
            build: 1764868800, local_build: 1764868800, commit: '3614893a1b2c', platform: 'linux-x86_64',
            status: active ? { state: 'connecte', dht_nodes: 412, dht_size: 0, peers: 9, firewalled: false, download_bps: 0, upload_bps: 0, uptime_secs: 3 * 3600 + 1240, version: '0.1.0', build: 1764868800, memory_bytes: 212 * 1024 * 1024 } : null,
            maj: active ? {
                relais: true, serveur_version: '1.4.0', build: 1764868800, commit: '3614893a1b2c', state: 'a_jour', message: '',
                serveur: { version: '1.4.0', build: 1764868800, commit: '3614893a1b2c', published_at: 1764994320, notes: '' },
                latest: { build: 1764868800, commit: '3614893a1b2c', published_at: 1764994320, notes: '' },
                pending: null, precedent: true, bloquee: 0,
                historique: [
                    { version: '1.4.0', date: '2026-12-06', notes: 'Mode petit NAS, alertes de disque presque plein' },
                    { version: '1.3.2', date: '2026-12-02', notes: 'Veille des disques plus économe' },
                    { version: '1.3.0', date: '2026-11-28', notes: 'Interface web du serveur' },
                ],
            } : null,
            page_web: active && (web ? web.active : docker()) ? 47821 : null,
            page_web_acces: active && (web ? web.active : docker()) ? (web?.acces ?? 'reseau') : null,
            page_web_reglable: true,
            page_web_empreinte: active && web?.active && web.acces === 'public' ? '9C:4E:1A:77:D0:3B:52:E8:0F:A6:21:5C:93:BD:47:08:6E:F1:2A:C5:38:90:7D:B4:E2:13:6F:A9:04:58:CB:71' : null,
            tunnel_port: web?.active && web.acces === 'tunnel' ? 47821 : null,
            compte_web: active && (web ? web.active : docker()) ? { pseudo: 'damien', fingerprint: '7F3A·C2D9', set_at: Math.floor(Date.now() / 1000) - 600 } : null,
            torznab: active ? torznab : null,
            config: relayConfig, fiches: 18432, fiches_pairs: 17210, data_bytes: 2.7 * GB, disk_free: 41 * GB, disk_total: 64 * GB,
            cache_ceiling_mb: 30 * 1024,
            veille: relayConfig.veille?.active ? { working: false, next_at: Math.floor(Date.now() / 1000 / 3600 + 2) * 3600, last_at: Math.floor(Date.now() / 1000 / 3600 - 1) * 3600, last_secs: 190, last_fiches: 214 } : null,
        };
    },
    serveur_config: ({ config }) => { relayConfig = config; return { saved: true }; },
    serveur_journal: () => ({ text: 'veldrad : nœud DHT prêt sur le port 47814\nmise à jour : serveur 1.4.0 vérifié (Ed25519) et installé\nrendez-vous : 9 Veldra trouvés\nArchive.org : 312 fiches mises à jour\npairs : 1 240 fiches reçues de 5 pairs\nséance de veille : 3 min, 214 nouvelles fiches\n' }),
    serveur_torznab: ({ action }) => {
        if (action === 'cle') torznab = { ...torznab, key: Math.random().toString(16).slice(2).padEnd(32, '7').slice(0, 32) };
        if (action === 'lan-oui' || action === 'lan-non') {
            const on = action === 'lan-oui';
            torznab = { ...torznab, lan: on, lan_open: on, lan_urls: on ? tzUrls() : [] };
        }
        return torznab;
    },
    serveur_prepared_token: () => ({ token: '9f2c41d8b7e05a63c1f4e8d29a7b5c3e0d6f1a84b2c97e5d3f0a1b6c8e4d2f7a' }),
    serveur_find: () => ({ found: [{ host: '192.168.1.20', port: 47820, ready: true, platform: 'linux-aarch64', version: '1.4.0' }] }),
    serveur_adopt: ({ host }) => {
        const conn = { id: `c${nextId++}`, name: host, type: 'nas', kind: 'direct', host, port: 47820, username: '', auth: 'password', has_secret: true, last_ok: Math.floor(Date.now() / 1000), installed: true };
        connections.push(conn);
        activeId = conn.id;
        server = conn;
        installed = true;
        return { configured: true, host, port: 47820 };
    },
    serveur_firewall: ({ ports }) => ({ tool: 'ufw', opened: [...ports.tcp.map((p) => `${p}/tcp`), ...ports.udp.map((p) => `${p}/udp`), ...ports.tcp_local.map((p) => `${p}/tcp`)] }),
    serveur_save_text: ({ name }) => `C:\\Users\\moi\\Documents\\${name}`,
    serveur_web_account: () => ({ saved: true }),
    serveur_web_page: ({ active: on, acces }) => { web = { active: on, acces }; return { saved: true }; },
    serveur_web_open: () => ({ url: web?.acces === 'tunnel' ? 'http://localhost:47821/' : `${web?.acces === 'public' ? 'https' : 'http'}://${server.host}:47821/` }),
    serveur_alerts: () => ({ hors_ligne: true, disque: true, maj: true }),
    serveur_alerts_save: () => ({ saved: true }),
    serveur_key_info: () => (installed ? { copie: true, fingerprint: '7F3A·C2D9·41BE·08F6', created_at: Math.floor(Date.now() / 1000) - 3 * 3600, host: 'nas' } : { copie: false }),
    serveur_key_save: () => 'C:\\Users\\moi\\Documents\\veldra-serveur-nas.veldra-serveur',
    serveur_key_restore: () => ({ done: true }),
    serveur_action: ({ action }) => {
        if (action.startsWith('maj-')) return { done: true };
        active = action !== 'arreter';
        return { done: true };
    },
};

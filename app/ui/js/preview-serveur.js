/**
 * Faux service de l'aperçu : Réglages › Serveur (relais en mémoire).
 */
const GB = 1024 ** 3;
// `?serveur=docker` : aperçu ouvert sur un conteneur déjà relié et installé.
const scenario = new URLSearchParams(location.search).get('serveur');
let server = scenario === 'docker'
    ? { configured: true, kind: 'direct', host: '192.168.1.20', port: 47820, username: '', auth: 'password', fingerprint: '' }
    : { configured: false, job: null };
let installed = scenario === 'docker';
let active = true;
let job = null;
let relayConfig = {
    cache_limit_mb: 20 * 1024, upload_limit_kib: 0, keep_adult: false, archive_org: true, peers: true,
    refresh: 'semaine', custom: [], veille: { active: true, every_hours: 3, seed_between: true }, upnp: false, fiche_port: 47812, torrent_port: 47813, dht_port: 47814,
};
let torznab = {
    key: '5f0c2e9a7b14d8e36a90c1f2b4d7e815', url: 'http://127.0.0.1:47811/torznab', api_path: '/api', local_port: 47811,
    lan: false, lan_open: false, lan_port: 47818, lan_urls: [], lan_error: null,
};
const tzUrls = () => ['http://100.87.41.12:47818/torznab', 'http://172.17.0.1:47818/torznab'];
const docker = () => server.kind === 'direct';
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
    serveur_get: () => ({ ...server, installed, has_secret: server.configured, job }),
    serveur_save: ({ config }) => {
        if (!config.host) throw 'Adresse du serveur invalide.';
        server = { configured: true, kind: config.kind || 'ssh', host: config.host, port: config.port, username: config.username ?? '', auth: config.auth ?? 'password', fingerprint: '' };
        if (docker()) {
            installed = true;
            active = true;
            relayConfig = { ...relayConfig, shares: relayConfig.shares ?? [] };
        }
        return { ...server, installed, has_secret: true, job };
    },
    serveur_forget: () => { server = { configured: false }; return { configured: false, job }; },
    serveur_test: () => { server.fingerprint = test().fingerprint; return test(); },
    serveur_trust: () => test(),
    serveur_install: () => runJob('installation', [
        'Serveur linux-x86_64 joint.', 'Envoi du service Veldra Mesh…', 'Installation en mode utilisateur',
        'Version 3614893a1b2c vérifiée sur ce serveur', 'Fichiers installés dans ~/.local/share/veldra-relais',
        'Service veldra-relais démarré', 'Relais installé et démarré.',
    ], () => { installed = true; active = true; }),
    serveur_uninstall: () => runJob('desinstallation', ['Relais désinstallé'], () => { installed = false; }),
    serveur_job: () => ({ job }),
    serveur_state: () => {
        if (!installed) return { installed: false };
        return {
            installed: true, mode: docker() ? 'docker' : 'utilisateur', service: active ? 'active' : 'inactive',
            folders: docker() ? [{ name: 'Films', path: '/partages/Films' }, { name: 'Musique', path: '/partages/Musique' }] : undefined,
            build: 1764868800, local_build: 1764868800, commit: '3614893a1b2c', platform: 'linux-x86_64',
            status: active ? { state: 'connecte', dht_nodes: 412, dht_size: 0, peers: 9, firewalled: false, download_bps: 0, upload_bps: 0, uptime_secs: 3 * 3600 + 1240, version: '0.1.0', build: 1764868800 } : null,
            torznab: active ? torznab : null,
            config: relayConfig, fiches: 18432, fiches_pairs: 17210, data_bytes: 2.7 * GB, disk_free: 41 * GB, disk_total: 64 * GB,
            cache_ceiling_mb: 30 * 1024,
            veille: relayConfig.veille?.active ? { working: false, next_at: Math.floor(Date.now() / 1000 / 3600 + 2) * 3600, last_at: Math.floor(Date.now() / 1000 / 3600 - 1) * 3600, last_secs: 190, last_fiches: 214 } : null,
        };
    },
    serveur_config: ({ config }) => { relayConfig = config; return { saved: true }; },
    serveur_journal: () => ({ text: 'veldrad : nœud DHT prêt sur le port 47814\nrendez-vous : 9 Veldra trouvés\npairs : 1 240 fiches reçues de 5 pairs\n' }),
    serveur_torznab: ({ action }) => {
        if (action === 'cle') torznab = { ...torznab, key: Math.random().toString(16).slice(2).padEnd(32, '7').slice(0, 32) };
        if (action === 'lan-oui' || action === 'lan-non') {
            const on = action === 'lan-oui';
            torznab = { ...torznab, lan: on, lan_open: on, lan_urls: on ? tzUrls() : [] };
        }
        return torznab;
    },
    serveur_action: ({ action }) => { active = action !== 'arreter'; return { done: true }; },
};

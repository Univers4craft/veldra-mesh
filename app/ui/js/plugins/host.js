/**
 * Pont entre Veldra Mesh et les plugins de la Boutique.
 *
 * Un plugin tourne dans une iframe `sandbox="allow-scripts"` (origine
 * opaque : il ne voit ni la page de Veldra, ni son stockage, ni les
 * commandes du logiciel). Il ne peut que nous envoyer des messages :
 *   { veldra: 1, id, method, params }  →  { veldra: 1, id, result | error }
 * Chaque méthode demande une permission de son manifeste, montrée à
 * l'utilisateur avant l'installation. Jamais : clés, mots de passe, clé de
 * créateur, fichiers, commandes Tauri. Voir docs/PLUGINS.md et, pour les
 * créateurs d'intégrations, docs/INTEGRATIONS.md.
 */
import { api } from '../api.js';
import { locale, t } from '../i18n.js';
import { el, toast } from '../ui.js';
import { applyTheme, clearTheme } from './theme.js';

/** iframe → plugin (et l'endroit où il est affiché). */
const frames = new Map();
const VIEWS = ['accueil', 'catalogue', 'partages', 'telechargements', 'chat', 'messages', 'reglages'];
const MAX_STORAGE = 1024 * 1024;
const MAX_CALLS_PER_SECOND = 40;

/** Crée l'iframe d'une page de plugin. `place` : 'menu' ou 'home'. */
export function pluginFrame(plugin, page, place) {
    const frame = el('iframe', {
        class: 'plugin-frame',
        title: plugin.name,
        sandbox: 'allow-scripts',
        referrerpolicy: 'no-referrer',
        allow: '',
        src: pageUrl(plugin.id, page),
    });
    frames.set(frame, { plugin, place, calls: 0, second: 0 });
    return frame;
}

const BASE = navigator.userAgent.includes('Windows') ? 'http://plugin.localhost/' : 'plugin://localhost/';

export function pageUrl(id, page) {
    return `${BASE}${id}/${page}`;
}

/** Oublie les iframes retirées de la page. */
function sweep() {
    frames.forEach((_, frame) => { if (!frame.isConnected) frames.delete(frame); });
}

/** Prévient tous les plugins affichés (changement de thème…). */
export function broadcast(event, data) {
    sweep();
    frames.forEach((_, frame) => frame.contentWindow?.postMessage({ veldra: 1, event, data }, '*'));
}

window.addEventListener('message', (event) => {
    const msg = event.data;
    if (!msg || msg.veldra !== 1 || typeof msg.method !== 'string') return;
    const entry = [...frames.entries()].find(([frame]) => frame.contentWindow === event.source);
    if (!entry) return;
    const [frame, ctx] = entry;
    const reply = (body) => frame.contentWindow?.postMessage({ veldra: 1, id: msg.id, ...body }, '*');
    const second = Math.floor(Date.now() / 1000);
    if (ctx.second !== second) { ctx.second = second; ctx.calls = 0; }
    ctx.calls += 1;
    if (ctx.calls > MAX_CALLS_PER_SECOND) { reply({ error: 'too_many_calls' }); return; }
    run(ctx, msg.method, msg.params ?? {})
        .then((result) => reply({ result: result ?? null }))
        .catch((err) => reply({ error: typeof err === 'string' ? err : err?.message ?? 'error' }));
});

function need(ctx, permission) {
    if (!ctx.plugin.permissions.includes(permission)) throw new Error(`permission_missing:${permission}`);
}

const str = (v, max) => (typeof v === 'string' ? v.slice(0, max) : '');

async function run(ctx, method, p) {
    const { plugin } = ctx;
    switch (method) {
    case 'info':
        return {
            id: plugin.id, name: plugin.name, version: plugin.version, place: ctx.place,
            permissions: [...plugin.permissions], locale: locale(),
            theme: document.documentElement.dataset.theme === 'light' ? 'light' : 'dark',
        };
    case 'navigate': {
        const view = str(p.view, 40);
        if (!VIEWS.includes(view)) throw new Error('unknown_view');
        location.hash = view;
        return null;
    }
    case 'toast':
        need(ctx, 'notify');
        toast(`${plugin.name} : ${str(p.text, 200)}`);
        return null;
    case 'storage.get': need(ctx, 'storage'); return store(plugin.id)[str(p.key, 100)] ?? null;
    case 'storage.keys': need(ctx, 'storage'); return Object.keys(store(plugin.id));
    case 'storage.set': {
        need(ctx, 'storage');
        const data = { ...store(plugin.id), [str(p.key, 100)]: p.value };
        const raw = JSON.stringify(data);
        if (raw.length > MAX_STORAGE) throw new Error('storage_full');
        localStorage.setItem(storageKey(plugin.id), raw);
        return null;
    }
    case 'storage.remove': {
        need(ctx, 'storage');
        const data = store(plugin.id);
        delete data[str(p.key, 100)];
        localStorage.setItem(storageKey(plugin.id), JSON.stringify(data));
        return null;
    }
    case 'catalogue.search': {
        need(ctx, 'catalogue');
        const limit = Math.max(1, Math.min(50, Number(p.limit) || 20));
        const offset = Math.max(0, Number(p.offset) || 0);
        const r = await api.catalogueSearch({
            category: str(p.category, 20) || null, genre: null, query: str(p.query, 200),
            year_min: null, year_max: null, sort: p.sort === 'title' ? 'titre' : 'recent', offset, limit,
        });
        return {
            total: r.total,
            items: r.items.map((i) => ({ id: i.id, title: i.title, year: i.year ?? null, category: i.category })),
        };
    }
    case 'catalogue.fiche': need(ctx, 'catalogue'); return api.catalogueFiche(str(p.id, 200));
    case 'catalogue.open':
        need(ctx, 'catalogue');
        document.dispatchEvent(new CustomEvent('fiche:open', { detail: str(p.id, 200) }));
        return null;
    case 'downloads.list': {
        need(ctx, 'downloads');
        const list = await api.torrents();
        return list.map(publicDownload);
    }
    case 'downloads.add': {
        need(ctx, 'downloads');
        const magnet = str(p.magnet, 8192);
        if (!magnet.startsWith('magnet:?')) throw new Error('bad_magnet');
        if (!(await confirmDownload(plugin, magnet))) throw new Error('refused_by_user');
        await api.torrentAdd(magnet);
        return null;
    }
    case 'shares.list': {
        need(ctx, 'shares');
        const [settings, states] = await Promise.all([api.settings(), api.shares()]);
        // Jamais le chemin du dossier : seulement ce que montre la fiche.
        return (settings.shares ?? []).map((share) => {
            const state = states.find((s) => s.path === share.path) ?? {};
            return {
                title: share.title || share.path.split(/[\\/]/).filter(Boolean).pop() || '',
                category: share.category,
                status: state.status ?? 'preparation',
                total_bytes: state.total_bytes ?? 0,
                wanted: Boolean(state.wanted),
                magnet: state.status === 'partage' ? state.magnet ?? null : null,
            };
        });
    }
    case 'theme.set':
        need(ctx, 'theme');
        applyTheme(plugin.id, p.vars ?? {}, true);
        return null;
    case 'theme.reset':
        need(ctx, 'theme');
        clearTheme(plugin.id);
        return null;
    default:
        throw new Error('unknown_method');
    }
}

/** Ce qu'un plugin voit d'un téléchargement (ni dossier ni erreur brute). */
function publicDownload(d) {
    return {
        id: d.id, name: d.name, state: d.state, progress: d.progress,
        total_bytes: d.total_bytes ?? 0, downloaded_bytes: d.downloaded_bytes ?? 0,
        download_bps: d.download_bps ?? 0, upload_bps: d.upload_bps ?? 0, eta_secs: d.eta_secs ?? null,
        peers: d.peers ?? 0, seeders: d.seeders ?? 0,
    };
}

/**
 * Événement « downloads.finished » : envoyé aux plugins affichés qui ont la
 * permission downloads, quand un téléchargement se termine. La liste n'est
 * relue que si un tel plugin est ouvert.
 */
const WATCH_MS = 5000;
let progressSeen = null;
setInterval(async () => {
    sweep();
    const listening = [...frames.entries()].filter(([, ctx]) => ctx.plugin.permissions.includes('downloads'));
    if (!listening.length) { progressSeen = null; return; }
    let list;
    try { list = await api.torrents(); } catch { return; }
    const before = progressSeen;
    progressSeen = new Map(list.map((d) => [d.id, d.progress]));
    if (!before) return;
    for (const d of list) {
        const was = before.get(d.id);
        if (was !== undefined && was < 1 && d.progress >= 1) {
            const data = publicDownload(d);
            listening.forEach(([frame]) => frame.contentWindow?.postMessage({ veldra: 1, event: 'downloads.finished', data }, '*'));
        }
    }
}, WATCH_MS);

const storageKey = (id) => `plugin.${id}.data`;

function store(id) {
    try { return JSON.parse(localStorage.getItem(storageKey(id))) ?? {}; } catch { return {}; }
}

/** Efface les données d'un plugin désinstallé. */
export function forgetData(id) {
    try { localStorage.removeItem(storageKey(id)); } catch { /* rien à effacer */ }
}

/** Un plugin propose un téléchargement : l'utilisateur décide, à chaque fois. */
function confirmDownload(plugin, magnet) {
    return new Promise((resolve) => {
        const name = new URLSearchParams(magnet.slice(8)).get('dn') || magnet.slice(0, 80);
        const dialog = el('dialog', { class: 'modal' },
            el('div', { class: 'modal__head' }, el('h2', { class: 'modal__title', text: t('plugins.dl.title') })),
            el('div', { class: 'modal__body' },
                el('p', { text: t('plugins.dl.text', { plugin: plugin.name }) }),
                el('p', { class: 'plugin-confirm__name', text: name })),
            el('div', { class: 'modal__foot' },
                el('button', { class: 'btn btn--ghost', type: 'button', text: t('boutique.cancel'), onclick: () => dialog.close('no') }),
                el('button', { class: 'btn btn--primary', type: 'button', text: t('plugins.dl.ok'), onclick: () => dialog.close('yes') })));
        dialog.addEventListener('close', () => { dialog.remove(); resolve(dialog.returnValue === 'yes'); });
        document.body.append(dialog);
        dialog.showModal();
    });
}

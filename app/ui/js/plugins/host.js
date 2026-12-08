/**
 * Pont entre Veldra Mesh et les plugins de la Boutique.
 *
 * Un plugin tourne dans une iframe `sandbox="allow-scripts"` (origine
 * opaque : il ne voit ni la page de Veldra, ni son stockage, ni les
 * commandes du logiciel). Il ne peut que nous envoyer des messages :
 *   { veldra: 1, id, method, params }  →  { veldra: 1, id, result | error }
 * Chaque méthode demande une permission de son manifeste, montrée à
 * l'utilisateur avant l'installation. Jamais : clés, mots de passe, clé de
 * créateur, fichiers, commandes Tauri. Voir docs/PLUGINS.md.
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

/**
 * Prévient les plugins affichés (changement de thème…). Avec `permission`,
 * seulement ceux qui l'ont : un événement ne donne rien de plus que ce que
 * la permission permet déjà de lire.
 */
export function broadcast(event, data, permission = null) {
    sweep();
    frames.forEach((ctx, frame) => {
        if (permission && !ctx.plugin.permissions.includes(permission)) return;
        frame.contentWindow?.postMessage({ veldra: 1, event, data }, '*');
    });
}

const hasFrameWith = (permission) => {
    sweep();
    return [...frames.values()].some((ctx) => ctx.plugin.permissions.includes(permission));
};

/** De nouvelles fiches : `catalogue.changed` aux plugins « catalogue ». */
let catalogueTimer = 0;
function catalogueChanged() {
    clearTimeout(catalogueTimer);
    // Un relevé des pairs envoie plusieurs signaux de suite : un seul événement.
    catalogueTimer = setTimeout(() => broadcast('catalogue.changed', {}, 'catalogue'), 1500);
}
document.addEventListener('catalogue:changed', catalogueChanged);
document.addEventListener('catalogue:synced', catalogueChanged);

/**
 * Téléchargements terminés : `download.finished` aux plugins « downloads ».
 * Relevé toutes les 5 s, seulement tant qu'un tel plugin est affiché.
 */
const FINISH_POLL_MS = 5000;
let finishState = null; // nom → état au relevé précédent
async function watchDownloads() {
    if (!hasFrameWith('downloads')) { finishState = null; return; }
    let list;
    try { list = await api.torrents(); } catch { return; }
    const now = new Map(list.map((d) => [d.id ?? d.name, d]));
    if (finishState) {
        now.forEach((d, key) => {
            const before = finishState.get(key);
            if (d.state === 'termine' && before && before !== 'termine') {
                broadcast('download.finished', { name: d.name, size_bytes: d.total_bytes ?? null }, 'downloads');
            }
        });
    }
    finishState = new Map([...now].map(([key, d]) => [key, d.state]));
}
setInterval(watchDownloads, FINISH_POLL_MS);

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
            items: r.items.map((i) => ({
                id: i.id, title: i.title, year: i.year ?? null, category: i.category,
                size_bytes: i.size_bytes ?? 0, publisher_name: i.publisher_name ?? '',
                variant: i.variant ?? null, rating: i.rating ?? null,
            })),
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
        return list.map((d) => ({
            name: d.name, state: d.state, progress: d.progress,
            download_bps: d.download_bps ?? 0, upload_bps: d.upload_bps ?? 0, eta_secs: d.eta_secs ?? null,
        }));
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
        const list = await api.shares();
        // Jamais le chemin : seulement le nom du dossier ou du fichier.
        return (Array.isArray(list) ? list : list?.shares ?? []).map((s) => ({
            name: String(s.path ?? '').split(/[\\/]/).filter(Boolean).pop() ?? '',
            status: s.status,
            total_bytes: s.total_bytes ?? 0,
            progress: s.status === 'preparation' && s.total_bytes ? Math.min(1, (s.done_bytes ?? 0) / s.total_bytes) : (s.status === 'partage' ? 1 : 0),
        }));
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

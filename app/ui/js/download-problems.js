/**
 * Download explanations: real availability (peers seen,
 * connected, verified data), possible problem with the action that
 * fixes it, and engine status banner (port, disk space, queue).
 * The codes come from the service (`service/src/torrent/diagnose.rs`).
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { el, errorMessage, formatBytes, toast } from './ui.js';

/** Opens a settings page (Downloads, Network…). */
function openSettings(page) {
    document.dispatchEvent(new CustomEvent('settings:page', { detail: page }));
    location.hash = 'reglages';
}

function openFolder(path) {
    api.openFolder(path).catch((err) => toast(errorMessage(err), 'error'));
}

const ACTIONS = {
    reseau: () => ({ label: t('dl.act.network'), run: () => openSettings('s-reseau') }),
    dossier: () => ({ label: t('dl.act.changeFolder'), run: () => openSettings('s-telechargements') }),
};

/** Problem → action button, if there is one. */
const PROBLEM_ACTION = {
    pairs_injoignables: 'reseau',
    port_ferme: 'reseau',
    espace_disque: 'dossier',
    dossier_inaccessible: 'dossier',
};

/**
 * True while the download is still looking for its first sources:
 * magnet link metadata not yet received, or no connected peer and
 * nothing received. A diagnosed problem (after a few minutes) takes
 * over with its explanation.
 */
export function isSearching(item) {
    if (item.problem) return false;
    if (item.state === 'metadonnees') return true;
    return item.state === 'actif' && !item.peers && !item.downloaded_bytes && item.availability !== 'web';
}

/** Animated "Please wait" box during the search for sources. */
export function searchingBox(item) {
    if (!isSearching(item)) return null;
    const step = item.state === 'metadonnees' ? 'metadonnees' : item.peers_seen > 0 ? 'connexion' : 'pairs';
    return el('div', { class: 'download-search', role: 'status' },
        el('span', { class: 'download-search__radar', 'aria-hidden': 'true' },
            el('span'), el('span'), el('span'), el('i')),
        el('div', { class: 'download-search__text' },
            el('strong', { text: t(`dl.search.${step}`, { n: item.peers_seen }) }),
            el('p', { text: t('dl.search.wait') }),
            mutualAidLine(item)));
}

/**
 * After a few minutes with nobody, the service asks the connected
 * Veldra whether they share this file (`service/src/sharers.rs`).
 */
function mutualAidLine(item) {
    const e = item.entraide;
    if (!e || !e.demandes) return null;
    const key = e.partageurs > 0 ? 'dl.search.entraideOui' : 'dl.search.entraideNon';
    return el('p', { class: 'download-search__mutual-aid', text: t(key, { n: e.partageurs > 0 ? e.partageurs : e.demandes }) });
}

/** Peers seen and connected, and whether verified data is really arriving. */
export function availabilityLine(item) {
    if (isSearching(item)) return null;
    if (!['actif', 'metadonnees'].includes(item.state) || item.availability === 'complet') return null;
    const parts = [t(`dl.avail.${item.availability}`, { n: item.peers, seen: item.peers_seen, host: item.web_host || '' })];
    if (item.seeders > 0) parts.push(t('dl.seeders', { n: item.seeders }));
    return el('span', { class: `availability availability--${item.availability}`, text: parts.join(' · ') });
}

/** Problem box: what, why, what to do. */
export function problemBox(item, health) {
    if (!item.problem) return null;
    const code = item.problem;
    const vars = {
        n: item.peers_seen,
        port: health?.port ?? '',
        missing: item.missing_bytes ? formatBytes(item.missing_bytes) : '',
        reserve: health ? formatBytes(health.reserve_bytes) : '',
    };
    const text = code === 'espace_disque' && !item.missing_bytes
        ? t('dl.problem.espace_disque.erreur')
        : t(`dl.problem.${code}.text`, vars);
    const action = ACTIONS[PROBLEM_ACTION[code]]?.();
    const severe = ['espace_disque', 'dossier_inaccessible', 'fichier_torrent_introuvable', 'erreur', 'port_ferme'].includes(code);
    return el('div', { class: `alert ${severe ? 'alert--danger' : 'alert--warning'} download__problem`, role: 'status' },
        el('strong', { text: t(`dl.problem.${code}.title`, vars) }),
        el('p', { text }),
        code === 'aucun_pair' && mutualAidLine(item),
        item.error && code !== 'espace_disque' && el('p', { class: 'download__detail', text: t('dl.detail', { error: item.error }) }),
        el('div', { class: 'row' },
            action && el('button', { class: 'btn btn--ghost btn--sm', type: 'button', onclick: action.run, text: action.label }),
            code === 'espace_disque' && item.folder && el('button', {
                class: 'btn btn--ghost btn--sm', type: 'button', onclick: () => openFolder(item.folder), text: t('dl.openFolder'),
            })));
}

/** Banner at the top of the list: torrent port and disk space. */
export function renderHealth(node, health) {
    const notes = [];
    if (health && !health.listening) {
        notes.push(note(t('dl.health.port', { port: health.port }), ACTIONS.reseau()));
    }
    if (health?.disk_low) {
        notes.push(note(t('dl.health.disk', {
            free: formatBytes(health.free_bytes ?? 0), reserve: formatBytes(health.reserve_bytes),
        }), ACTIONS.dossier()));
    }
    node.replaceChildren(...notes);
    node.hidden = notes.length === 0;
}

function note(text, action) {
    return el('div', { class: 'alert alert--warning download__health' },
        el('span', { text }),
        el('button', { class: 'btn btn--ghost btn--sm', type: 'button', onclick: action.run, text: action.label }));
}

/** Summary addition: queue. */
export function queueSummary(health) {
    if (!health || (!health.queued && !health.waiting_disk)) return '';
    const parts = [];
    if (health.queued) parts.push(t('dl.queued', { n: health.queued, max: health.max_active }));
    if (health.waiting_disk) parts.push(t('dl.waitingDisk', { n: health.waiting_disk }));
    return parts.join(' · ');
}

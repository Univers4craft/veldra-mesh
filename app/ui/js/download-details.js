/**
 * Détails d'un téléchargement, sous sa ligne : ses fichiers (avec « Lire »
 * pendant le téléchargement et « Ouvrir » une fois reçus, dans la
 * visionneuse close) et sa santé avancée (verdict, carte des morceaux,
 * pairs, progression par fichier). Le panneau garde son nœud d'un
 * rafraîchissement à l'autre pour ne pas clignoter.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { el, formatBytes, icon } from './ui.js';
import { openCast } from './tv-cast.js';
import { openViewer } from './viewer.js';
import { trackersPanel } from './trackers-panel.js';

/** Genres lisibles en cours de route (le moteur suit la lecture). */
const STREAMABLE = ['video', 'audio'];
const VIEWABLE = ['video', 'audio', 'image', 'pdf', 'texte'];

const panels = new Map();

/** Bouton « Lire » / « Ouvrir » d'un fichier, ou rien s'il ne s'ouvre pas. */
export function fileButton(torrentId, file, { compact = false } = {}) {
    // Sur la ligne du téléchargement : libellé court, détail en infobulle.
    if (!VIEWABLE.includes(file.kind)) return null;
    const ready = file.have >= file.size;
    const stream = STREAMABLE.includes(file.kind);
    if (!ready && !stream) return null;
    const label = stream ? (ready ? t('dl.play') : t('dl.playStreaming')) : t('dl.open');
    const short = stream ? t('dl.play') : t('dl.open');
    return el('button', {
        class: `btn ${compact ? 'btn--primary' : 'btn--ghost'} btn--sm download__open`,
        type: 'button',
        title: label,
        onclick: () => openViewer(torrentId, file, { partial: !ready }),
    }, icon(stream ? 'play' : 'view-large', 'icon--sm'), el('span', { text: compact ? short : label }));
}

/** Bouton « Envoyer sur la télé » d'une vidéo ou musique reçue en entier. */
export function castButton(torrentId, file, title) {
    if (!STREAMABLE.includes(file.kind) || file.have < file.size) return null;
    return el('button', {
        class: 'icon-btn download__cast', type: 'button', title: t('tv.button'), 'aria-label': t('tv.button'),
        onclick: () => openCast(torrentId, file.index, title ?? file.path.split('/').pop()),
    }, icon('cast'));
}

/** Bouton télé de la ligne, pour le fichier principal terminé. */
export function mainCastButton(item) {
    const main = item.main_file;
    if (!main?.ready) return null;
    return castButton(item.id, { index: main.index, kind: main.kind, size: 1, have: 1 }, item.name);
}

/** Bouton de la ligne pour le fichier principal (le plus gros). */
export function mainButton(item) {
    const main = item.main_file;
    if (!main || ['erreur', 'metadonnees'].includes(item.state)) return null;
    const file = { index: main.index, kind: main.kind, path: item.name, size: 1, have: main.ready ? 1 : 0 };
    return fileButton(item.id, file, { compact: true });
}

export function isOpen(id) {
    return panels.has(id);
}

export function toggle(id) {
    if (panels.has(id)) panels.delete(id);
    else panels.set(id, { tab: 'fichiers', node: el('div', { class: 'download__details' }) });
}

/** Retire les panneaux des téléchargements qui ont disparu. */
export function forget(ids) {
    for (const id of panels.keys()) if (!ids.includes(id)) panels.delete(id);
}

/** Nœud du panneau d'un téléchargement ouvert, rempli en tâche de fond. */
export function panelFor(item) {
    const panel = panels.get(item.id);
    if (!panel) return null;
    fill(item, panel);
    return panel.node;
}

async function fill(item, panel) {
    let data;
    try {
        data = await api.torrentDetail(item.id);
    } catch {
        data = null;
    }
    if (panels.get(item.id) !== panel) return;
    const tabs = el('div', { class: 'download__tabs', role: 'tablist' },
        ['fichiers', 'sante', 'trackers'].map((tab) => el('button', {
            class: 'chip', type: 'button', role: 'tab', 'aria-selected': String(panel.tab === tab),
            text: t(`dl.tab.${tab}`),
            onclick: () => { panel.tab = tab; fill(item, panel); },
        })));
    // Le panneau des trackers garde son état (saisie, vérification) d'un
    // rafraîchissement de la liste à l'autre.
    if (panel.tab === 'trackers') {
        panel.trackers ??= trackersPanel(item.id);
        panel.node.replaceChildren(tabs, panel.trackers);
        return;
    }
    panel.trackers = null;
    const body = !data
        ? el('p', { class: 'muted', text: t('dl.noDetails') })
        : panel.tab === 'fichiers' ? filesView(item, data) : healthView(data);
    panel.node.replaceChildren(tabs, body);
}

function filesView(item, data) {
    if (!data.files.length) return el('p', { class: 'muted', text: t('dl.noDetails') });
    return el('ul', { class: 'download-files' }, data.files.map((file) => {
        const percent = file.size ? Math.floor((file.have / file.size) * 100) : 100;
        return el('li', { class: 'download-file' },
            el('span', { class: 'download-file__name', text: file.path, title: file.path }),
            el('span', { class: 'download-file__meta', text: `${formatBytes(file.size)} · ${percent} %` }),
            el('progress', { class: 'progress download-file__bar', max: '100', value: String(percent) }),
            el('span', { class: 'download-file__actions' }, castButton(item.id, file), fileButton(item.id, file) ?? el('span', {
                class: 'download-file__none muted',
                text: VIEWABLE.includes(file.kind) ? t('dl.whenDone') : t('dl.notViewable'),
            })));
    }));
}

function healthView(d) {
    const p = d.peers;
    const pieces = d.pieces_total
        ? t('dl.health.pieces', { have: d.pieces_have, total: d.pieces_total, size: formatBytes(d.piece_bytes) })
        : t('dl.health.noMap');
    const facts = [
        [t('dl.health.peersSeen'), p.seen],
        [t('dl.health.peersLive'), p.live],
        [t('dl.health.seeders'), p.seeders],
        [t('dl.health.connecting'), p.connecting + p.queued],
        [t('dl.health.dead'), p.dead],
        [t('dl.health.notNeeded'), p.not_needed],
        [t('dl.health.avgPiece'), d.avg_piece_ms == null ? '—' : `${(d.avg_piece_ms / 1000).toFixed(1)} s`],
        [t('dl.health.fetched'), formatBytes(d.fetched_bytes)],
    ];
    return el('div', { class: 'download-health-detail' },
        el('div', { class: `alert download-verdict download-verdict--${d.verdict}`, role: 'status' },
            el('strong', { text: t(`dl.verdict.${d.verdict}.title`) }),
            el('p', { text: t(`dl.verdict.${d.verdict}.text`) })),
        el('p', { class: 'download__meta', text: pieces }),
        d.map.length ? pieceMap(d.map) : null,
        el('dl', { class: 'download-facts' }, facts.map(([k, v]) => el('div', {}, el('dt', { text: k }), el('dd', { text: String(v) })))),
        el('h4', { class: 'download-health-detail__title', text: t('dl.health.perFile') }),
        el('ul', { class: 'download-files download-files--compact' }, d.files.map((f) => {
            const percent = f.size ? Math.floor((f.have / f.size) * 100) : 100;
            return el('li', { class: 'download-file' },
                el('span', { class: 'download-file__name', text: f.path, title: f.path }),
                el('span', { class: 'download-file__meta', text: `${formatBytes(f.have)} / ${formatBytes(f.size)}` }),
                el('progress', { class: 'progress download-file__bar', max: '100', value: String(percent) }));
        })));
}

/** Carte des morceaux : une case par groupe, plus foncée quand il est reçu. */
function pieceMap(map) {
    const canvas = el('canvas', { class: 'piece-map', width: String(map.length * 6), height: '18', 'aria-label': t('dl.health.map') });
    requestAnimationFrame(() => {
        const style = getComputedStyle(canvas);
        const done = style.getPropertyValue('--piece-done').trim();
        const empty = style.getPropertyValue('--piece-empty').trim();
        const ctx = canvas.getContext('2d');
        map.forEach((value, i) => {
            ctx.fillStyle = empty;
            ctx.fillRect(i * 6, 0, 5, 18);
            if (value > 0) {
                ctx.fillStyle = done;
                ctx.globalAlpha = 0.35 + (0.65 * value) / 100;
                ctx.fillRect(i * 6, 0, 5, 18);
                ctx.globalAlpha = 1;
            }
        });
    });
    return canvas;
}

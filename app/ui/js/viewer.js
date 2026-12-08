/**
 * Visionneuse close des téléchargements : vidéo, audio, image, PDF et texte
 * s'affichent dans Veldra Mesh, jamais dans un programme du système. Rien de
 * ce que contient un fichier ne s'exécute : les médias sont seulement
 * décodés, le PDF est dessiné par pdf.js (embarqué, scripts du document
 * jamais lancés), le texte est montré brut (même du HTML).
 * Une vidéo peut se lire pendant son téléchargement : le moteur fait venir
 * en priorité les passages demandés.
 */
import { api } from './api.js';
import { playableUrl } from './compat.js';
import { t } from './i18n.js';
import { trackPlayback } from './resume.js';
import { subtitleBar } from './subtitles.js';
import { el, errorMessage, icon } from './ui.js';

/** Au-delà, un texte n'est montré qu'en partie. */
const TEXT_MAX = 2 * 1024 * 1024;
/** Pages d'un PDF dessinées au plus. */
const PDF_PAGES_MAX = 300;

let dialog = null;
let stage = null;
let session = 0;

function build() {
    const title = el('h2', { class: 'modal__title viewer__title', id: 'viewer-title' });
    stage = el('div', { class: 'viewer__stage' });
    dialog = el('dialog', { class: 'modal viewer', 'aria-labelledby': 'viewer-title' },
        el('div', { class: 'modal__head' },
            title,
            el('button', {
                class: 'icon-btn', type: 'button', title: t('viewer.close'), 'aria-label': t('viewer.close'),
                onclick: () => dialog.close(),
            }, icon('close'))),
        el('p', { class: 'viewer__notice' }, icon('shield', 'icon--sm'), el('span', { 'data-viewer-notice': '' })),
        stage);
    dialog.addEventListener('close', clear);
    document.body.append(dialog);
}

/** Arrête la lecture : le service cesse alors d'envoyer ce fichier. */
function clear() {
    session += 1;
    for (const media of stage.querySelectorAll('video, audio')) {
        media.pause();
        media.removeAttribute('src');
        media.load();
    }
    stage.replaceChildren();
}

function failure(text) {
    return el('div', { class: 'alert alert--warning viewer__error', role: 'status' }, el('p', { text }));
}

/**
 * Ouvre un fichier : `file` vient de `torrentFiles` (index, path, kind…),
 * `partial` indique qu'il n'est pas encore entièrement reçu.
 */
export async function openViewer(torrentId, file, { partial = false } = {}) {
    if (!dialog) build();
    clear();
    const mine = session;
    dialog.querySelector('.viewer__title').textContent = file.path.split('/').pop();
    dialog.querySelector('[data-viewer-notice]').textContent = partial ? t('viewer.noticeStreaming') : t('viewer.notice');
    if (!dialog.open) dialog.showModal();
    let url;
    try {
        // Vidéo reçue en entier : version lisible préparée si besoin.
        url = !partial && ['video', 'audio'].includes(file.kind)
            ? await playableUrl(torrentId, file, stage, () => mine === session)
            : await api.mediaUrl(torrentId, file.index);
        if (!url) return;
        stage.replaceChildren();
    } catch (err) {
        stage.append(failure(errorMessage(err)));
        return;
    }
    if (mine !== session) return;
    const show = RENDERERS[file.kind];
    if (!show) {
        stage.append(failure(t('viewer.unsupported')));
        return;
    }
    try {
        await show(url, mine, partial, { torrentId, file });
    } catch (err) {
        if (mine === session) stage.replaceChildren(failure(t('viewer.unreadable', { error: errorMessage(err?.message ?? err) })));
    }
}

const RENDERERS = {
    video: (url, mine, partial, ctx) => playable('video', url, partial, ctx, mine),
    audio: (url, mine, partial, ctx) => playable('audio', url, partial, ctx, mine),
    image: (url) => new Promise((resolve, reject) => {
        const img = el('img', { class: 'viewer__image', alt: '', src: url });
        img.addEventListener('load', resolve, { once: true });
        img.addEventListener('error', () => reject(new Error(t('viewer.badImage'))), { once: true });
        stage.append(img);
    }),
    texte: showText,
    pdf: showPdf,
};

async function playable(tag, url, partial, { torrentId, file }, mine) {
    const media = el(tag, { class: `viewer__${tag}`, controls: true, autoplay: true, preload: 'metadata', src: url, dataset: partial ? { partial: '1' } : {} });
    const player = el('div', { class: 'viewer__player' }, media);
    media.addEventListener('error', () => {
        if (!media.getAttribute('src')) return; // fermeture
        player.replaceWith(failure(t(media.dataset.partial ? 'viewer.badCodecPartial' : 'viewer.badCodec')));
    }, { once: true });
    stage.append(player);
    trackPlayback(media, player, torrentId, file.index);
    if (tag !== 'video') return;
    // Sous-titres : ceux du torrent sont cherchés à côté de la vidéo.
    let files = [];
    try {
        const list = await api.torrentFiles(torrentId);
        files = Array.isArray(list) ? list : [];
    } catch { /* sans liste, il reste le fichier local et OpenSubtitles */ }
    if (mine !== session) return;
    player.append(subtitleBar(media, { torrentId, name: file.path, files }));
}

async function showText(url, mine) {
    const response = await fetch(url);
    if (!response.ok) throw new Error(t('viewer.notReady'));
    const buffer = await response.arrayBuffer();
    if (mine !== session) return;
    const cut = buffer.byteLength > TEXT_MAX;
    const text = new TextDecoder('utf-8').decode(cut ? buffer.slice(0, TEXT_MAX) : buffer);
    if (cut) stage.append(el('p', { class: 'muted', text: t('viewer.textCut') }));
    stage.append(el('pre', { class: 'viewer__text', text }));
}

async function showPdf(url, mine) {
    const loading = el('p', { class: 'muted', text: t('viewer.loading') });
    stage.append(loading);
    const response = await fetch(url);
    if (!response.ok) throw new Error(t('viewer.notReady'));
    const data = new Uint8Array(await response.arrayBuffer());
    const pdfjs = await import('../vendor/pdfjs/pdf.min.mjs');
    pdfjs.GlobalWorkerOptions.workerSrc = new URL('../vendor/pdfjs/pdf.worker.min.mjs', import.meta.url).href;
    const task = pdfjs.getDocument({
        data,
        isEvalSupported: false,
        enableXfa: false,
        useWasm: false,
        standardFontDataUrl: new URL('../vendor/pdfjs/standard_fonts/', import.meta.url).href,
    });
    try {
        await drawPdf(await task.promise, loading, mine);
    } finally {
        task.destroy();
    }
}

async function drawPdf(doc, loading, mine) {
    if (mine !== session) return;
    const pages = el('div', { class: 'viewer__pages' });
    loading.replaceWith(el('p', { class: 'muted', text: t('viewer.pages', { n: doc.numPages }) }), pages);
    const width = Math.max(320, stage.clientWidth - 48);
    for (let n = 1; n <= Math.min(doc.numPages, PDF_PAGES_MAX); n += 1) {
        if (mine !== session) break;
        const page = await doc.getPage(n);
        const base = page.getViewport({ scale: 1 });
        const ratio = window.devicePixelRatio || 1;
        const viewport = page.getViewport({ scale: (width / base.width) * ratio });
        const canvas = el('canvas', { class: 'viewer__page', width: String(Math.floor(viewport.width)), height: String(Math.floor(viewport.height)) });
        pages.append(canvas);
        await page.render({ canvasContext: canvas.getContext('2d'), canvas, viewport }).promise;
    }
}

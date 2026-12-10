/**
 * Mes partages : résumé technique d'un partage (qualité, audio, langues…)
 * et fenêtre « Infos » avec tout ce que sa fiche publie, NFO compris.
 * Le NFO vient du .nfo trouvé dans le dossier partagé (voir service/src/nfo.rs).
 */
import { t } from './i18n.js';
import { bindDialog, el, formatBytes, icon } from './ui.js';

const TECH = ['resolution', 'codec', 'hdr', 'source', 'audio', 'langues', 'sous_titres', 'duree', 'debit', 'format', 'pistes', 'pages'];

/** NFO recollé depuis les détails « nfo.1 », « nfo.2 »… */
export function nfoOf(media) {
    if (!media) return null;
    const parts = Object.keys(media)
        .map((k) => [Number(/^nfo\.(\d+)$/.exec(k)?.[1]), k])
        .filter(([n]) => n > 0)
        .sort((a, b) => a[0] - b[0])
        .map(([, k]) => media[k]);
    return parts.length ? parts.join('') : null;
}

/** « 1080p · HEVC 10 bits · AAC 5.1 · FR, EN » pour la ligne d'un partage. */
export function techSummary(state) {
    const m = state?.media ?? {};
    return ['resolution', 'codec', 'hdr', 'audio', 'langues'].map((k) => m[k]).filter(Boolean).join(' · ');
}

let dialog = null;

function ensureDialog() {
    if (dialog) return dialog;
    dialog = el('dialog', { class: 'modal modal--wide share-info', 'aria-labelledby': 'share-info-title' },
        el('div', { class: 'modal__head' },
            el('h2', { class: 'modal__title', id: 'share-info-title' }),
            el('button', { class: 'icon-btn', type: 'button', 'data-close': '', title: t('common.close'), 'aria-label': t('common.close') }, icon('close'))),
        el('div', { class: 'modal__body share-info__body' }));
    document.body.append(dialog);
    bindDialog(dialog);
    return dialog;
}

/** Ouvre la fenêtre d'infos d'un partage. */
export function openShareInfo(share, state, name) {
    const d = ensureDialog();
    d.querySelector('.modal__title').textContent = name;
    const media = state?.media ?? {};
    const info = state?.info ?? {};
    const rows = [];
    const row = (label, value) => {
        if (value === null || value === undefined || value === '') return;
        rows.push(el('dt', { text: label }), el('dd', { text: String(value) }));
    };
    row(t('cat.category'), t(`category.${share.category}`));
    row(t('cat.size'), state?.total_bytes ? formatBytes(state.total_bytes) : null);
    row(t('shares.infoFolder'), share.path);
    row(t('shares.infoHash'), state?.info_hash || null);
    row(t('detail.titre_original'), info.original_title || null);
    row(t('shares.infoYear'), info.year ?? null);
    for (const key of TECH) row(t(`detail.${key}`), media[key]);
    const nfo = nfoOf(media);
    d.querySelector('.share-info__body').replaceChildren(...[
        el('dl', { class: 'kv share-info__kv' }, rows),
        info.overview ? el('p', { class: 'share-info__overview', text: info.overview }) : null,
        el('section', { class: 'share-info__nfo' },
            el('h3', { class: 'share-info__title' }, icon('info', 'icon--sm'), t('listing.nfo')),
            nfo
                ? el('pre', { class: 'fp-nfo', text: nfo })
                : el('p', { class: 'field__help', text: t(state?.status === 'partage' ? 'shares.noNfo' : 'shares.nfoLater') }),
            nfo && el('p', { class: 'field__help', text: t('shares.nfoHelp') })),
    ].filter(Boolean));
    d.showModal();
}

/**
 * Fiche : « Même fichier publié N fois ». Les copies (même nom de torrent,
 * même taille) viennent de partageurs différents ; le catalogue n'en montre
 * qu'une carte, celle de la copie la mieux partagée, avec « ×N ». Ici, on
 * les voit toutes et on peut passer à une autre.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { el, formatBytes, icon } from './ui.js';

const RANK_CLASS = { fiable: 'good', douteux: 'bad', pieges: 'bad' };

export function listingCopies(f) {
    const box = el('section', { class: 'fb-card listing-copies', hidden: true });
    api.catalogueCopies(f.id).then((copies) => {
        if (!Array.isArray(copies) || copies.length < 2) return;
        const total = copies.reduce((n, c) => n + (c.peers ?? 0), 0);
        box.hidden = false;
        box.append(
            el('header', { class: 'listing-copies__head' },
                icon('layers', 'icon--sm'),
                el('strong', { text: t('copies.title', { n: copies.length }) }),
                el('span', { class: 'muted', text: t('copies.same') }),
                total > 0 && el('span', { class: 'badge listing-copies__total', text: t('copies.total', { n: total }) })),
            el('ul', { class: 'listing-copies__list' }, copies.map((c) => {
                const current = c.id === f.id;
                return el('li', { class: `listing-copies__item${current ? ' is-current' : ''}` },
                    el('span', { class: 'listing-copies__name', text: c.publisher_name || t('copies.unknown') }),
                    el('span', { class: 'listing-copies__meta muted', text: `${c.publisher_fingerprint} · ${formatBytes(c.size_bytes)}` }),
                    ['fiable', 'douteux', 'pieges'].includes(c.rank)
                        && el('span', { class: `listing-copies__rank listing-copies__rank--${RANK_CLASS[c.rank]}`, text: t(`copies.rank.${c.rank}`) }),
                    el('span', { class: 'listing-copies__peers', text: c.peers === null || c.peers === undefined ? t('copies.unchecked') : t(c.peers === 1 ? 'copies.peersOne' : 'copies.peers', { n: c.peers }) }),
                    c.chosen && el('span', { class: 'badge listing-copies__chosen', text: t('copies.chosen') }),
                    current
                        ? el('span', { class: 'listing-copies__here muted', text: t('copies.here') })
                        : el('button', {
                            class: 'btn btn--ghost btn--sm', type: 'button', text: t('copies.take'),
                            onclick: () => document.dispatchEvent(new CustomEvent('fiche:open', { detail: c.id })),
                        }));
            })),
            el('p', { class: 'muted listing-copies__note', text: t('copies.note') }));
    }).catch(() => { /* bloc facultatif : la fiche reste complète sans lui */ });
    return box;
}

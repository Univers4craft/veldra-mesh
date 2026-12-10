/**
 * Appli « Saisons à compléter » : pour chaque série suivie, les épisodes
 * possédés (vert), ceux qu'on peut télécharger (bleu, d'un clic) et ceux
 * introuvables pour l'instant (gris).
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, toast } from '../ui.js';
import { cover, downloadListing } from './covers.js';

export function buildSeasons(body) {
    const out = el('div', { class: 'seasons' });

    async function getAll(list) {
        let n = 0;
        for (const id of list) {
            if (await downloadListing(id, true)) n += 1;
        }
        if (n) toast(t('seasons.started', { n }));
        await refresh();
    }

    function season(s) {
        const chips = [];
        const available = new Map(s.available.map((a) => [a.episode, a.fiche]));
        for (let e = 1; e <= s.total; e += 1) {
            const label = String(e);
            if (s.have.includes(e)) {
                chips.push(el('span', { class: 'ep ep--have', text: label, title: t('seasons.have') }));
            } else if (available.has(e)) {
                chips.push(el('button', {
                    class: 'ep ep--available', type: 'button', text: label, title: t('seasons.get'),
                    onclick: () => getAll([available.get(e)]),
                }));
            } else {
                chips.push(el('span', { class: 'ep ep--missing', text: label, title: t('seasons.missing') }));
            }
        }
        const done = s.have.length >= s.total && s.total > 0;
        return el('div', { class: 'season' },
            el('div', { class: 'season__head' },
                el('strong', { text: t('seasons.season', { n: s.season }) }),
                el('span', { class: 'widget__meta', text: done ? t('seasons.complete') : t('seasons.count', { have: s.have.length, total: s.total }) }),
                s.available.length > 1 && el('button', {
                    class: 'btn btn--ghost btn--sm', type: 'button', text: t('seasons.getAll', { n: s.available.length }),
                    onclick: () => getAll(s.available.map((a) => a.fiche)),
                }),
                s.pack && el('button', {
                    class: 'btn btn--ghost btn--sm', type: 'button', text: t('seasons.pack'),
                    onclick: () => getAll([s.pack]),
                })),
            el('div', { class: 'season__eps' }, ...chips));
    }

    async function refresh() {
        const list = await api.followsSeasons();
        if (!list.length) {
            out.replaceChildren(
                el('p', { class: 'widget__hint', text: t('seasons.empty') }),
                el('button', {
                    class: 'btn btn--primary btn--sm', type: 'button', text: t('seasons.openSeries'),
                    onclick: () => document.dispatchEvent(new CustomEvent('desktop:open', { detail: 'series' })),
                }));
            return;
        }
        out.replaceChildren(...list.map((series) => el('section', { class: 'seasons__series' },
            el('div', { class: 'seasons__title' },
                cover(series.cover, 'serie', series.title, 'seasons__cover'),
                el('div', {},
                    el('strong', { text: series.title }),
                    el('p', { class: 'widget__meta', text: t('seasons.summary', { available: series.available, missing: series.missing }) }))),
            ...(series.seasons.length
                ? series.seasons.map(season)
                : [el('p', { class: 'widget__hint', text: t('seasons.unknown') })]))));
    }

    body.append(
        el('div', { class: 'seasons__legend' },
            el('span', { class: 'ep ep--have', text: t('seasons.legendHave') }),
            el('span', { class: 'ep ep--available', text: t('seasons.legendAvailable') }),
            el('span', { class: 'ep ep--missing', text: t('seasons.legendMissing') })),
        out);
    return refresh;
}

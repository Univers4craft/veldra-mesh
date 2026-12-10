/**
 * Appli « Suivi de séries » : un mur d'affiches des séries suivies (état,
 * progression de la collection, prochain épisode), une bande « À venir »,
 * et la fiche détaillée de chaque série (voir series-detail.js). Le service
 * vérifie toutes les minutes, prévient par une notification et peut
 * télécharger tout seul les nouveaux épisodes.
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { debounce, el, errorMessage, icon, toast } from '../ui.js';
import { cover } from './covers.js';
import { buildDetail } from './series-detail.js';
import { airLabel, daysUntil, progressOf, statusBadge } from './series-parts.js';

export function buildSeries(body) {
    const state = { work: null, data: null, report: new Map(), stamp: '' };
    const root = el('div', { class: 'sw' });
    let seenOnce = false;

    async function act(run) {
        try {
            await run();
            await refresh(true);
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    }

    const open = (work) => {
        state.work = work;
        render();
        root.scrollIntoView({ block: 'start' });
    };

    // --- Recherche ---------------------------------------------------------
    const input = el('input', { class: 'input sw-search__input', type: 'search', placeholder: t('series.search'), 'aria-label': t('series.search') });
    const results = el('ul', { class: 'sw-results' });
    input.addEventListener('input', debounce(async () => {
        const q = input.value.trim();
        if (q.length < 2) {
            results.replaceChildren();
            return;
        }
        try {
            const found = await api.catalogueSearch({
                category: 'serie', genre: null, query: q, year_min: null, year_max: null,
                sort: '', offset: 0, limit: 6,
            });
            results.replaceChildren(...found.items.map((item) => el('li', { class: 'sw-result' },
                cover(item.has_image ? item.id : null, 'serie', item.title, 'sw-result__cover'),
                el('span', { class: 'sw-result__title', text: item.year ? `${item.title} (${item.year})` : item.title }),
                el('button', {
                    class: 'btn btn--primary btn--sm', type: 'button', text: t('series.follow'),
                    onclick: () => followListing(item),
                }))));
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    }, 300));

    async function followListing(item) {
        try {
            const f = await api.catalogueListing(item.id);
            if (!f.work?.startsWith('tv:')) {
                toast(t('series.noWork'), 'error');
                return;
            }
            await api.followAdd(f.work, f.title);
            toast(t('series.followed', { title: f.title }));
            input.value = '';
            results.replaceChildren();
            await refresh(true);
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    }

    // --- Mur ---------------------------------------------------------------
    function card(s) {
        const p = progressOf(state.report.get(s.work));
        const next = s.show?.next;
        return el('button', {
            class: `sw-card${s.fresh > 0 ? ' sw-card--fresh' : ''}`, type: 'button',
            title: s.title, onclick: () => open(s.work),
        },
        cover(s.cover, 'serie', s.title, 'sw-card__cover'),
        el('span', { class: 'sw-card__shade' }),
        el('span', { class: 'sw-card__top' },
            statusBadge(s.show),
            s.fresh > 0 && el('span', { class: 'badge badge--fresh', text: t('series.fresh', { n: s.fresh }) })),
        el('span', { class: 'sw-card__info' },
            el('strong', { class: 'sw-card__title', text: s.title }),
            el('span', { class: 'sw-card__line', text: next ? airLabel(next) : (s.latest ? t('series.latestShort', { episode: s.latest.episode }) : t('series.noEpisodeShort')) }),
            p.total > 0 && el('progress', {
                class: 'progress sw-meter', max: String(p.total), value: String(p.have),
                title: t('series.owned', p), 'aria-label': t('series.owned', p),
            })));
    }

    function upcoming(items) {
        const next = items
            .filter((s) => s.show?.next?.date && daysUntil(s.show.next.date) >= 0)
            .sort((a, b) => a.show.next.date.localeCompare(b.show.next.date))
            .slice(0, 8);
        if (!next.length) return null;
        return el('section', { class: 'sw-upcoming' },
            el('h4', { class: 'sw-heading' }, icon('calendar', 'icon--sm'), el('span', { text: t('series.upcoming') })),
            el('div', { class: 'sw-upcoming__row' }, ...next.map((s) => el('button', {
                class: 'sw-up', type: 'button', onclick: () => open(s.work),
            },
            cover(s.cover, 'serie', s.title, 'sw-up__cover'),
            el('span', { class: 'sw-up__text' },
                el('strong', { text: s.title }),
                el('span', { class: 'sw-up__when', text: airLabel(s.show.next) }))))));
    }

    function stats(items) {
        let fresh = 0; let toGet = 0; let running = 0;
        for (const s of items) {
            fresh += s.fresh;
            toGet += state.report.get(s.work)?.available ?? 0;
            if (s.show?.status === 'en_cours') running += 1;
        }
        const figure = (value, label) => el('span', { class: 'sw-stat' },
            el('strong', { class: 'sw-stat__value', text: String(value) }),
            el('span', { class: 'sw-stat__label', text: label }));
        return el('div', { class: 'sw-stats' },
            figure(items.length, t('series.statFollowed')),
            figure(running, t('series.statRunning')),
            figure(fresh, t('series.statFresh')),
            figure(toGet, t('series.statToGet')));
    }

    function wall() {
        const { items, suggested } = state.data;
        const nodes = [
            el('header', { class: 'sw-top' },
                el('div', { class: 'sw-search' }, icon('search', 'icon--sm sw-search__icon'), input),
                items.length > 0 && stats(items)),
            results,
        ];
        if (!items.length) {
            nodes.push(el('div', { class: 'sw-empty' },
                icon('tv', 'sw-empty__icon'),
                el('p', { text: t('series.empty') })));
        } else {
            nodes.push(upcoming(items),
                el('h4', { class: 'sw-heading' }, icon('tv', 'icon--sm'), el('span', { text: t('series.mine') })),
                el('div', { class: 'sw-wall' }, ...items.map(card)));
        }
        if (suggested.length) {
            nodes.push(el('h4', { class: 'sw-heading' }, icon('download', 'icon--sm'), el('span', { text: t('series.fromDownloads') })),
                el('div', { class: 'sw-suggest' }, ...suggested.map((s) => el('div', { class: 'sw-suggest__item' },
                    cover(s.cover, 'serie', s.title, 'sw-suggest__cover'),
                    el('span', { class: 'sw-suggest__title', text: s.title }),
                    el('button', {
                        class: 'btn btn--ghost btn--sm', type: 'button', text: t('series.follow'),
                        onclick: () => act(() => api.followAdd(s.work, s.title)),
                    })))));
        }
        return nodes;
    }

    function render() {
        if (!state.data) return;
        const s = state.work && state.data.items.find((i) => i.work === state.work);
        if (state.work && !s) state.work = null;
        root.classList.toggle('sw--detail', Boolean(s));
        root.replaceChildren(...(s
            ? [buildDetail(s, state.report.get(s.work), {
                back: () => open(null),
                act,
            })]
            : wall()));
    }

    async function refresh(force = false) {
        const [data, report] = await Promise.all([api.follows(), api.followsSeasons().catch(() => [])]);
        const stamp = JSON.stringify([data, report]);
        // Rien de changé : on ne refait pas l'écran (onglet de saison, défilement gardés).
        if (!force && stamp === state.stamp) return;
        state.stamp = stamp;
        state.data = data;
        state.report = new Map(report.map((r) => [r.work, r]));
        render();
        // Ouverte : les nouveautés comptent comme vues pour la prochaine fois.
        if (!seenOnce && data.items.some((s) => s.fresh > 0)) {
            seenOnce = true;
            api.followsSeen().catch(() => {});
        }
    }

    body.classList.add('sw-window');
    body.append(root);
    return refresh;
}

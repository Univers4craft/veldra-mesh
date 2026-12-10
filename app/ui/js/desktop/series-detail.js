/**
 * Fiche d'une série suivie : grande image de fond, affiche, état, note,
 * chaîne, genres et résumé (TMDB, sinon la fiche du catalogue), dernier et
 * prochain épisode, réglages du suivi, puis les saisons avec chaque épisode
 * possédé, à télécharger d'un clic, ou introuvable.
 */
import { api } from '../api.js';
import { imageDataUrl } from '../catalogue-cards.js';
import { t } from '../i18n.js';
import { el, icon, toast } from '../ui.js';
import { cover, downloadListing, openListing } from './covers.js';
import { airLabel, episodeCode, progressOf, statusBadge } from './series-parts.js';

const QUALITIES = ['', '720p', '1080p', '2160p'];
/** Images de fond déjà chargées (une par série, gardées le temps de la session). */
const backdrops = new Map();
/** Saison choisie dans chaque série. */
const chosenSeason = new Map();

export function buildDetail(s, report, { back, act }) {
    const show = s.show ?? {};
    const hero = el('div', { class: 'sw-hero' },
        el('div', { class: 'sw-hero__art' }, cover(s.cover, 'serie', s.title, 'sw-hero__blur')),
        el('span', { class: 'sw-hero__shade' }),
        el('button', { class: 'btn btn--ghost btn--sm sw-back', type: 'button', onclick: back },
            icon('chevron', 'icon--sm'), el('span', { text: t('series.back') })),
        el('div', { class: 'sw-hero__body' },
            cover(s.cover, 'serie', s.title, 'sw-hero__poster'),
            el('div', { class: 'sw-hero__text' },
                el('h3', { class: 'sw-hero__title', text: s.title }),
                el('div', { class: 'sw-hero__meta' }, ...metaLine(show)),
                el('div', { class: 'sw-genres' }))));
    loadBackdrop(s.work, hero.querySelector('.sw-hero__art'));

    const overview = el('p', { class: 'sw-overview', text: show.overview || '' });
    const genres = hero.querySelector('.sw-genres');
    fillGenres(genres, show.genres ?? []);
    if (!show.overview && s.cover) {
        // Pas encore de fiche TMDB : le résumé et les genres de la fiche du catalogue.
        api.catalogueListing(s.cover).then((f) => {
            overview.textContent = f.description || '';
            if (!show.genres?.length && f.details?.genres) fillGenres(genres, f.details.genres.split(',').map((g) => g.trim()));
        }).catch(() => {});
    }

    return el('div', { class: 'sw-detail' },
        hero,
        el('div', { class: 'sw-detail__grid' },
            el('div', { class: 'sw-detail__main' },
                overview,
                el('div', { class: 'sw-eps' }, ...episodeCards(s, show)),
                seasonsBlock(s, report, act)),
            settings(s, act)));
}

function metaLine(show) {
    const parts = [];
    if (show.first_year) {
        const end = show.status === 'en_cours' || show.status === 'production' ? '' : (show.last_year ?? '');
        parts.push(el('span', { text: end && end !== show.first_year ? `${show.first_year} – ${end}` : `${show.first_year}${end ? '' : ' –'}` }));
    }
    if (show.network) parts.push(el('span', { text: show.network }));
    if (show.seasons?.length) parts.push(el('span', { text: t('series.seasonsCount', { n: show.seasons.length }) }));
    if (show.rating > 0) parts.push(el('span', { class: 'sw-rating' }, icon('star', 'icon--sm'), el('span', { text: show.rating.toFixed(1) })));
    const badge = statusBadge(show);
    if (badge) parts.push(badge);
    return parts;
}

function fillGenres(box, genres) {
    box.replaceChildren(...genres.filter(Boolean).slice(0, 6).map((g) => el('span', { class: 'sw-genre', text: g })));
}

async function loadBackdrop(work, art) {
    let src = backdrops.get(work);
    if (src === undefined) {
        try {
            const r = await api.followBackdrop(work);
            src = r.image_hex ? imageDataUrl(r.image_hex) : null;
        } catch {
            src = null;
        }
        backdrops.set(work, src);
    }
    if (!src) return;
    const img = el('img', { class: 'sw-hero__img', alt: '', decoding: 'async' });
    img.src = src;
    img.decode().then(() => art.replaceChildren(img)).catch(() => {});
}

function episodeCards(s, show) {
    const box = (kind, label, main, sub, action) => el('div', { class: `sw-ep sw-ep--${kind}` },
        el('span', { class: 'sw-ep__label', text: label }),
        el('strong', { class: 'sw-ep__main', text: main }),
        sub && el('span', { class: 'sw-ep__sub', text: sub }),
        action);
    const cards = [];
    if (show.next) cards.push(box('next', t('series.nextAir'), airLabel(show.next), show.next.name));
    else if (show.status === 'terminee' || show.status === 'annulee') cards.push(box('next', t('series.nextAir'), t('series.noMore'), null));
    if (show.last) cards.push(box('last', t('series.lastAir'), airLabel(show.last), show.last.name));
    cards.push(s.latest
        ? box('cat', t('series.inCatalogue'), s.latest.episode, t('series.torrentsCount', { n: s.torrents }),
            el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('series.open'), onclick: () => openListing(s.latest.fiche) }))
        : box('cat', t('series.inCatalogue'), t('series.noEpisodeShort'), null));
    return cards;
}

function settings(s, act) {
    const save = (quality, auto) => act(() => api.followSet(s.work, quality, auto));
    const name = `sw-q-${s.work}`;
    const quality = el('div', { class: 'segmented sw-quality', role: 'radiogroup', 'aria-label': t('series.quality') },
        ...QUALITIES.map((q) => {
            const input = el('input', { type: 'radio', name, value: q, checked: s.quality === q });
            input.addEventListener('change', () => save(q, s.auto));
            return el('label', {}, input, el('span', { text: q === '2160p' ? '4K' : (q || t('series.anyQuality')) }));
        }));
    const auto = el('input', { type: 'checkbox', checked: s.auto });
    auto.addEventListener('change', () => save(s.quality, auto.checked));
    return el('aside', { class: 'sw-panel' },
        el('h4', { class: 'sw-panel__title', text: t('series.settings') }),
        el('span', { class: 'sw-panel__label', text: t('series.quality') }),
        quality,
        el('label', { class: 'switch sw-panel__switch' }, el('span', { text: t('series.auto') }), auto),
        el('button', {
            class: 'btn btn--ghost btn--sm', type: 'button', text: t('series.all', { n: s.torrents }),
            onclick: () => document.dispatchEvent(new CustomEvent('catalogue:work', { detail: { work: s.work, title: s.title } })),
        }),
        el('button', {
            class: 'btn btn--ghost btn--sm sw-panel__danger', type: 'button',
            onclick: () => act(() => api.followRemove(s.work)),
        }, icon('trash', 'icon--sm'), el('span', { text: t('series.unfollow') })));
}

function seasonsBlock(s, report, act) {
    const seasons = report?.seasons ?? [];
    if (!seasons.length) return el('p', { class: 'widget__hint', text: t('seasons.unknown') });
    const names = new Map((s.show?.seasons ?? []).map((x) => [x.number, x]));
    const p = progressOf(report);
    let current = chosenSeason.get(s.work);
    if (!seasons.some((x) => x.season === current)) current = seasons.at(-1).season;
    const panel = el('div', { class: 'sw-season' });
    const tabs = el('div', { class: 'sw-tabs', role: 'tablist' });

    const get = async (ids) => {
        let n = 0;
        for (const id of ids) if (await downloadListing(id, true)) n += 1;
        if (n) toast(t('seasons.started', { n }));
        await act(async () => {});
    };

    function draw() {
        chosenSeason.set(s.work, current);
        tabs.replaceChildren(...seasons.map((x) => {
            const done = x.total > 0 && x.have.length >= x.total;
            return el('button', {
                class: `sw-tab${x.season === current ? ' sw-tab--on' : ''}${done ? ' sw-tab--done' : ''}`,
                type: 'button', role: 'tab', 'aria-selected': String(x.season === current),
                onclick: () => { current = x.season; draw(); },
            }, el('span', { text: t('seasons.season', { n: x.season }) }),
            el('span', { class: 'sw-tab__count', text: `${x.have.length}/${x.total}` }));
        }));
        const x = seasons.find((y) => y.season === current);
        const info = names.get(x.season);
        const available = new Map(x.available.map((a) => [a.episode, a.fiche]));
        const tiles = [];
        for (let e = 1; e <= x.total; e += 1) {
            const code = episodeCode({ season: x.season, episode: e });
            if (x.have.includes(e)) {
                tiles.push(el('span', { class: 'sw-tile sw-tile--have', title: `${code} · ${t('seasons.have')}` },
                    el('span', { class: 'sw-tile__n', text: String(e) })));
            } else if (available.has(e)) {
                tiles.push(el('button', {
                    class: 'sw-tile sw-tile--available', type: 'button', title: `${code} · ${t('seasons.get')}`,
                    onclick: () => get([available.get(e)]),
                }, el('span', { class: 'sw-tile__n', text: String(e) }), icon('download', 'sw-tile__icon')));
            } else {
                tiles.push(el('span', { class: 'sw-tile sw-tile--missing', title: `${code} · ${t('seasons.missing')}` },
                    el('span', { class: 'sw-tile__n', text: String(e) })));
            }
        }
        panel.replaceChildren(
            el('div', { class: 'sw-season__head' },
                el('div', {},
                    el('strong', { text: info?.name || t('seasons.season', { n: x.season }) }),
                    el('span', { class: 'widget__meta', text: [info?.year, t('seasons.count', { have: x.have.length, total: x.total })].filter(Boolean).join(' · ') })),
                el('div', { class: 'sw-season__actions' },
                    x.available.length > 1 && el('button', {
                        class: 'btn btn--primary btn--sm', type: 'button', text: t('seasons.getAll', { n: x.available.length }),
                        onclick: () => get(x.available.map((a) => a.fiche)),
                    }),
                    x.pack && el('button', {
                        class: 'btn btn--ghost btn--sm', type: 'button', text: t('seasons.pack'),
                        onclick: () => get([x.pack]),
                    }))),
            el('div', { class: 'sw-tiles' }, ...tiles));
    }
    draw();
    return el('section', { class: 'sw-seasons' },
        el('div', { class: 'sw-seasons__head' },
            el('h4', { class: 'sw-heading', text: t('series.collection') }),
            p.total > 0 && el('span', { class: 'widget__meta', text: t('series.owned', p) })),
        p.total > 0 && el('progress', { class: 'progress', max: String(p.total), value: String(p.have), 'aria-label': t('series.owned', p) }),
        tabs, panel);
}

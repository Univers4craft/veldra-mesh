/**
 * Settings › Scan: the catalogue's info sources (TMDB, music, books,
 * TVmaze/AniList, games, software and press) and the sources import, live,
 * then the catalogue state by category.
 */
import { api } from './api.js';
import { locale, t } from './i18n.js';
import { el, errorMessage, toast } from './ui.js';

const EVERY = 3000;
/** Sources, in display order, with the categories they handle. */
export const SOURCES = [
    { id: 'tmdb', key: 'tmdb', cats: ['film', 'serie'] },
    { id: 'tvmaze', key: null, cats: ['serie', 'film'] },
    { id: 'musicbrainz', key: null, cats: ['musique'] },
    { id: 'openlibrary', key: null, cats: ['livre'] },
    { id: 'igdb', key: null, cats: ['jeu'] },
    { id: 'wikidata', key: null, cats: ['logiciel', 'document'] },
];

export function initScan() {
    const view = document.getElementById('s-scan');
    const settings = document.querySelector('[data-view="reglages"]');
    const sources = view.querySelector('[data-scan-sources]');
    const categories = view.querySelector('[data-scan-categories]');
    let timer = null;

    view.querySelector('[data-scan-run]').addEventListener('click', async () => {
        try {
            await api.catalogueEnrich();
            toast(t('scan.started'));
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    });

    async function refresh() {
        if (!visible()) return;
        try {
            const data = await api.scanStatus();
            render(data);
        } catch {
            /* service unavailable: retry on the next tick */
        }
    }

    function render(data) {
        const byId = Object.fromEntries((data.scanners ?? []).map((s) => [s.id, s]));
        sources.replaceChildren(
            importCard(data.import),
            ...SOURCES.map((def) => sourceCard(def, byId[def.id])));
        categories.replaceChildren(table(data.categories ?? []));
    }

    const visible = () => !view.hidden && !settings.hidden;
    // Updated live only when the page is on screen.
    const follow = () => {
        clearInterval(timer);
        timer = null;
        if (!visible()) return;
        refresh();
        timer = setInterval(refresh, EVERY);
    };
    document.addEventListener('view:show', () => setTimeout(follow));
    document.addEventListener('settings:shown', () => setTimeout(follow));
}

/** State of a source: idle, nokey, running, error or done. */
export function scanState(s) {
    return !s ? 'idle' : !s.available ? 'nokey' : s.running ? 'running' : s.error ? 'error' : 'done';
}

function sourceCard(def, s) {
    const state = scanState(s);
    const rate = s?.seen ? Math.round((s.updated / s.seen) * 100) : 0;
    return el('article', { class: `card scan-card scan-card--${state}` },
        el('header', { class: 'scan-card__head' },
            el('span', { class: 'scan-card__dot', 'aria-hidden': 'true' }),
            el('h2', { class: 'scan-card__title', text: t(`scan.src.${def.id}`) }),
            el('span', { class: 'badge', text: t(`scan.state.${state}`) })),
        el('p', { class: 'scan-card__what', text: def.cats.map((c) => t(`category.${c}`)).join(' · ') }),
        el('div', { class: 'scan-card__figures' },
            figure(s?.seen ?? 0, t('scan.seen')),
            figure(s?.updated ?? 0, t('scan.updated')),
            figure(`${rate} %`, t('scan.rate'))),
        s?.running && s.current ? el('p', { class: 'scan-card__current', text: `${t('scan.current')} ${s.current}` }) : null,
        el('p', { class: 'scan-card__when', text: when(s) }),
        s?.error ? el('p', { class: 'scan-card__error', text: s.error }) : null,
        state === 'nokey'
            ? el('a', { class: 'widget__link', href: '#reglages', text: t('scan.addKey') })
            : el('button', {
                class: 'btn btn--ghost btn--sm scan-card__rerun', type: 'button', text: t('scan.rerun'),
                disabled: state === 'running', onclick: (e) => rerun(def.id, e.currentTarget),
            }));
}

async function rerun(id, button) {
    button.disabled = true;
    try {
        await api.catalogueEnrich(id);
        toast(t('scan.rerunStarted', { source: t(`scan.src.${id}`) }));
    } catch (err) {
        button.disabled = false;
        toast(errorMessage(err), 'error');
    }
}

function importCard(status) {
    const running = Boolean(status?.running);
    return el('article', { class: `card scan-card scan-card--${running ? 'running' : 'done'}` },
        el('header', { class: 'scan-card__head' },
            el('span', { class: 'scan-card__dot', 'aria-hidden': 'true' }),
            el('h2', { class: 'scan-card__title', text: t('scan.src.import') }),
            el('span', { class: 'badge', text: t(running ? 'scan.state.running' : 'scan.state.done') })),
        el('p', { class: 'scan-card__what', text: t('scan.importWhat') }),
        el('div', { class: 'scan-card__figures' }, figure(status?.imported ?? 0, t('scan.imported'))),
        status?.last_error ? el('p', { class: 'scan-card__error', text: status.last_error }) : null,
        status?.finished_at ? el('p', { class: 'scan-card__when', text: `${t('scan.last')} ${date(status.finished_at)}` }) : null);
}

function table(rows) {
    const head = el('div', { class: 'scan-row scan-row--head' },
        ...['category', 'total', 'image', 'description', 'waiting'].map((k) => el('span', { text: t(`scan.col.${k}`) })));
    return el('div', { class: 'scan-rows' }, head, ...rows.map((r) => {
        const pct = r.total ? Math.round((r.with_image / r.total) * 100) : 0;
        const bar = el('span', { class: 'scan-bar' }, el('span', { class: 'scan-bar__fill', dataset: { category: r.category } }));
        bar.firstChild.style.setProperty('--fill', `${pct}%`);
        return el('div', { class: 'scan-row' },
            el('span', { class: 'scan-row__cat', text: t(`category.${r.category}`) }),
            el('span', { text: n(r.total) }),
            el('span', { class: 'scan-row__image' }, bar, el('span', { text: `${n(r.with_image)} (${pct} %)` })),
            el('span', { text: n(r.with_description) }),
            el('span', { text: n(r.waiting) }));
    }));
}

function figure(value, label) {
    return el('div', { class: 'widget-figure' },
        el('span', { class: 'widget-figure__value', text: typeof value === 'number' ? n(value) : value }),
        el('span', { class: 'widget-figure__label', text: label }));
}

function when(s) {
    if (!s) return t('scan.notYet');
    if (s.running) return `${t('scan.since')} ${date(s.started_at)}`;
    return s.finished_at ? `${t('scan.last')} ${date(s.finished_at)}` : t('scan.notYet');
}

function date(secs) {
    return new Date(secs * 1000).toLocaleString(locale(), { dateStyle: 'short', timeStyle: 'short' });
}

function n(value) {
    return Number(value ?? 0).toLocaleString(locale());
}

/**
 * Desktop Calendar app: month or week view, user events
 * (kept by the service on this PC) and upcoming releases
 * (movies, series, games, albums) requested from the chosen sources.
 * Titles come from outside: they go through `el()`, never through HTML.
 */
import { api } from '../api.js';
import { locale, t } from '../i18n.js';
import { el, errorMessage, icon, prefs, toast } from '../ui.js';

const PREFS = 'home.calendar';
const SOURCES = ['tmdb', 'tvmaze', 'igdb', 'musicbrainz'];
const DEFAULT_SOURCES = ['tmdb', 'tvmaze', 'igdb'];
const POLL = 3000;
const PER_DAY = 3;

const pad = (n) => String(n).padStart(2, '0');
const iso = (d) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
const monthKey = (d) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}`;
const addDays = (d, n) => new Date(d.getFullYear(), d.getMonth(), d.getDate() + n);
const mondayOf = (d) => addDays(d, -((d.getDay() + 6) % 7));

function loadPrefs() {
    const saved = prefs.getJson(PREFS, {});
    return {
        view: saved.view === 'semaine' ? 'semaine' : 'mois',
        sources: Array.isArray(saved.sources) ? saved.sources.filter((s) => SOURCES.includes(s)) : DEFAULT_SOURCES,
    };
}

/** Country and language of the releases, from the interface language ("fr-FR"). */
function region() {
    const [lang, country] = locale().split('-');
    return { country: (country ?? 'FR').toUpperCase(), language: `${lang}-${(country ?? 'FR').toUpperCase()}` };
}

export function buildCalendar(body) {
    const state = { ...loadPrefs(), anchor: new Date(), selected: iso(new Date()), months: new Map(), panel: null };
    let timer = null;
    const root = el('div', { class: 'cal' });
    body.append(root);

    const savePrefs = () => prefs.setJson(PREFS, { view: state.view, sources: state.sources });

    /** Months covered by the display (a week can touch two). */
    function shownMonths() {
        if (state.view === 'mois') return [monthKey(state.anchor)];
        const start = mondayOf(state.anchor);
        return [...new Set([monthKey(start), monthKey(addDays(start, 6))])];
    }

    async function load() {
        clearTimeout(timer);
        const { country, language } = region();
        try {
            const replies = await Promise.all(shownMonths().map((m) => api.calendarMonth(m, state.sources, country, language)));
            shownMonths().forEach((m, i) => state.months.set(m, replies[i]));
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
        draw();
        const waiting = shownMonths().some((m) => state.months.get(m)?.loading?.length);
        if (waiting && body.isConnected) timer = setTimeout(load, POLL);
    }

    /** Events then releases of a day. */
    function itemsOf(day) {
        const month = state.months.get(day.slice(0, 7));
        if (!month) return [];
        return [
            ...month.events.filter((e) => e.date === day).map((e) => ({ type: 'event', ...e })),
            ...month.releases.filter((r) => r.date === day).map((r) => ({ type: 'release', ...r })),
        ];
    }

    function chip(item) {
        if (item.type === 'event') {
            const label = item.time ? `${item.time} ${item.title}` : item.title;
            return el('span', { class: 'cal-chip cal-chip--event', title: item.note || label, text: label });
        }
        return el('span', {
            class: `cal-chip cal-chip--${item.kind}`,
            title: [t(`cal.kind.${item.kind}`), item.title, item.detail].filter(Boolean).join(' · '),
            text: item.title,
        });
    }

    function dayCell(date, outside, compact) {
        const day = iso(date);
        const items = itemsOf(day);
        const shown = compact ? items.slice(0, PER_DAY) : items;
        const classes = ['cal-day'];
        if (outside) classes.push('cal-day--outside');
        if (day === iso(new Date())) classes.push('cal-day--today');
        if (day === state.selected) classes.push('cal-day--selected');
        return el('button', {
            class: classes.join(' '), type: 'button',
            'aria-label': date.toLocaleDateString(locale(), { dateStyle: 'full' }),
            onclick: () => { state.selected = day; state.panel = 'day'; draw(); },
        },
        el('span', { class: 'cal-day__num', text: compact ? String(date.getDate()) : date.toLocaleDateString(locale(), { weekday: 'short', day: 'numeric' }) }),
        ...shown.map(chip),
        items.length > shown.length ? el('span', { class: 'cal-day__more', text: t('cal.more', { n: items.length - shown.length }) }) : null);
    }

    function grid() {
        const names = [...Array(7)].map((_, i) => new Date(2024, 0, 1 + i).toLocaleDateString(locale(), { weekday: 'short' }));
        const head = names.map((n) => el('span', { class: 'cal-grid__name', text: n }));
        if (state.view === 'semaine') {
            const start = mondayOf(state.anchor);
            return el('div', { class: 'cal-grid cal-grid--week' },
                ...[...Array(7)].map((_, i) => dayCell(addDays(start, i), false, false)));
        }
        const first = new Date(state.anchor.getFullYear(), state.anchor.getMonth(), 1);
        const start = mondayOf(first);
        const cells = [];
        for (let i = 0; i < 42; i += 1) {
            const date = addDays(start, i);
            if (i >= 35 && date.getMonth() !== first.getMonth()) break;
            cells.push(dayCell(date, date.getMonth() !== first.getMonth(), true));
        }
        return el('div', { class: 'cal-grid' }, ...head, ...cells);
    }

    function title() {
        if (state.view === 'mois') return state.anchor.toLocaleDateString(locale(), { month: 'long', year: 'numeric' });
        const start = mondayOf(state.anchor);
        const end = addDays(start, 6);
        const f = (d) => d.toLocaleDateString(locale(), { day: 'numeric', month: 'short' });
        return `${f(start)} – ${f(end)} ${end.getFullYear()}`;
    }

    function move(delta) {
        const a = state.anchor;
        state.anchor = state.view === 'mois' ? new Date(a.getFullYear(), a.getMonth() + delta, 1) : addDays(a, 7 * delta);
        load();
    }

    function toolbar() {
        const viewButton = (v) => el('button', {
            class: `cal-seg__btn${state.view === v ? ' cal-seg__btn--on' : ''}`, type: 'button', text: t(`cal.view.${v}`),
            'aria-pressed': String(state.view === v),
            onclick: () => { state.view = v; savePrefs(); load(); },
        });
        return el('div', { class: 'cal-bar' },
            el('button', { class: 'icon-btn', type: 'button', text: '‹', 'aria-label': t('cal.prev'), onclick: () => move(-1) }),
            el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('cal.today'), onclick: () => { state.anchor = new Date(); state.selected = iso(new Date()); load(); } }),
            el('button', { class: 'icon-btn', type: 'button', text: '›', 'aria-label': t('cal.next'), onclick: () => move(1) }),
            el('strong', { class: 'cal-bar__title', text: title() }),
            el('div', { class: 'cal-seg', role: 'group' }, viewButton('mois'), viewButton('semaine')),
            el('button', { class: 'btn btn--ghost btn--sm', type: 'button', 'aria-expanded': String(state.panel === 'sources'), onclick: () => { state.panel = state.panel === 'sources' ? null : 'sources'; draw(); } },
                icon('filter', 'icon--sm'), t('cal.sources')),
            el('button', { class: 'btn btn--primary btn--sm', type: 'button', onclick: () => { state.panel = 'add'; draw(); } },
                icon('plus', 'icon--sm'), t('cal.add')));
    }

    function status() {
        const notes = [];
        const loading = new Set();
        const errors = {};
        for (const m of shownMonths()) {
            const month = state.months.get(m);
            (month?.loading ?? []).forEach((s) => loading.add(s));
            Object.assign(errors, month?.errors ?? {});
        }
        if (loading.size) notes.push(el('span', { class: 'cal-status__loading', text: t('cal.loading', { list: [...loading].map((s) => t(`cal.src.${s}`)).join(', ') }) }));
        for (const [source, message] of Object.entries(errors)) {
            notes.push(el('span', { class: 'cal-status__error', text: `${t(`cal.src.${source}`)} : ${message}` }));
        }
        if (Object.keys(errors).some((s) => s === 'tmdb' || s === 'igdb')) {
            notes.push(el('a', { class: 'widget__link', href: '#reglages', text: t('cal.keysLink'), onclick: () => document.dispatchEvent(new CustomEvent('settings:page', { detail: 's-cles' })) }));
        }
        return notes.length ? el('div', { class: 'cal-status' }, ...notes) : null;
    }

    function sourcesPanel() {
        return el('div', { class: 'cal-panel' },
            el('strong', { text: t('cal.sourcesTitle') }),
            ...SOURCES.map((s) => {
                const box = el('input', { type: 'checkbox', checked: state.sources.includes(s) });
                box.addEventListener('change', () => {
                    state.sources = box.checked ? [...state.sources, s] : state.sources.filter((x) => x !== s);
                    savePrefs();
                    load();
                });
                return el('label', { class: 'cal-panel__check' }, box,
                    el('span', {}, el('span', { class: `cal-dot cal-dot--${kindOf(s)}` }), t(`cal.src.${s}`)),
                    el('small', { class: 'cal-panel__help', text: t(`cal.srcHelp.${s}`) }));
            }));
    }

    function addPanel(existing) {
        const event = existing ?? { id: '', date: state.selected, time: '', title: '', note: '' };
        const form = el('form', { class: 'cal-panel cal-form' },
            el('strong', { text: existing ? t('cal.edit') : t('cal.add') }),
            el('input', { class: 'input', name: 'title', required: true, maxlength: '120', placeholder: t('cal.titlePlaceholder'), 'aria-label': t('cal.titlePlaceholder'), value: event.title }),
            el('div', { class: 'cal-form__row' },
                el('input', { class: 'input', type: 'date', name: 'date', required: true, value: event.date, 'aria-label': t('cal.date') }),
                el('input', { class: 'input', type: 'time', name: 'time', value: event.time, 'aria-label': t('cal.time') })),
            el('textarea', { class: 'input', name: 'note', rows: '2', maxlength: '1000', placeholder: t('cal.notePlaceholder'), 'aria-label': t('cal.notePlaceholder') }, event.note),
            el('div', { class: 'cal-form__row' },
                el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('cal.cancel'), onclick: () => { state.panel = 'day'; draw(); } }),
                el('button', { class: 'btn btn--primary btn--sm', type: 'submit', text: t('cal.save') })));
        form.addEventListener('submit', async (e) => {
            e.preventDefault();
            const f = form.elements;
            try {
                const saved = await api.calendarSave({ id: event.id, date: f.date.value, time: f.time.value, title: f.title.value, note: f.note.value });
                state.selected = saved.date;
                state.anchor = new Date(`${saved.date}T12:00:00`);
                state.panel = 'day';
                toast(t('cal.saved'));
                load();
            } catch (err) {
                toast(errorMessage(err), 'error');
            }
        });
        return form;
    }

    function dayPanel() {
        const items = itemsOf(state.selected);
        const date = new Date(`${state.selected}T12:00:00`);
        const row = (item) => {
            if (item.type === 'event') {
                return el('li', { class: 'cal-item' },
                    el('span', { class: 'cal-dot cal-dot--event' }),
                    el('span', { class: 'cal-item__text' },
                        el('strong', { text: item.time ? `${item.time} · ${item.title}` : item.title }),
                        item.note ? el('small', { text: item.note }) : null),
                    el('button', { class: 'icon-btn', type: 'button', 'aria-label': t('cal.edit'), onclick: () => { state.panel = { edit: item }; draw(); } }, icon('edit', 'icon--sm')),
                    el('button', { class: 'icon-btn', type: 'button', 'aria-label': t('cal.delete'), onclick: () => remove(item.id) }, icon('trash', 'icon--sm')));
            }
            return el('li', { class: 'cal-item' },
                el('span', { class: `cal-dot cal-dot--${item.kind}` }),
                el('span', { class: 'cal-item__text' },
                    el('strong', { text: item.title }),
                    el('small', { text: [t(`cal.kind.${item.kind}`), item.detail].filter(Boolean).join(' · ') })),
                el('button', { class: 'icon-btn', type: 'button', 'aria-label': t('cal.search'), title: t('cal.search'), onclick: () => searchCatalogue(item.title) }, icon('search', 'icon--sm')));
        };
        return el('div', { class: 'cal-panel' },
            el('strong', { class: 'cal-panel__title', text: date.toLocaleDateString(locale(), { dateStyle: 'full' }) }),
            items.length ? el('ul', { class: 'cal-list' }, ...items.map(row)) : el('p', { class: 'widget__hint', text: t('cal.empty') }));
    }

    async function remove(id) {
        try {
            await api.calendarDelete(id);
            load();
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    }

    function panel() {
        if (state.panel === 'sources') return sourcesPanel();
        if (state.panel === 'add') return addPanel(null);
        if (state.panel?.edit) return addPanel(state.panel.edit);
        if (state.panel === 'day') return dayPanel();
        return null;
    }

    function draw() {
        const side = panel();
        root.replaceChildren(toolbar(), status() ?? '',
            el('div', { class: `cal-main${side ? ' cal-main--side' : ''}` }, grid(), side));
    }

    draw();
    load();
    return null;
}

function kindOf(source) {
    return { tmdb: 'film', tvmaze: 'serie', igdb: 'jeu', musicbrainz: 'musique' }[source];
}

/** Searches for the release in the catalogue. */
function searchCatalogue(title) {
    const search = document.querySelector('[data-search]');
    if (!search) return;
    search.value = title;
    search.dispatchEvent(new Event('input', { bubbles: true }));
}

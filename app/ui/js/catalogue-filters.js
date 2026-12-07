/**
 * Panneau « Filtres » du catalogue : construit à partir d'une liste de
 * groupes, lu en une requête pour le service, avec un compteur de filtres
 * actifs et un bouton pour tout remettre à zéro.
 *
 * Les valeurs envoyées sont des clés connues ; le service ignore les autres.
 */
import { t } from './i18n.js';
import { el, icon, prefs } from './ui.js';

const SORTS = ['recent', 'ancien', 'titre', 'titre_desc', 'annee', 'annee_asc', 'taille', 'taille_asc'];

/** Groupes de pastilles : nom du champ, options, choix multiple ou unique. */
const CHIP_GROUPS = [
    { name: 'quality', options: ['2160p', '1080p', '720p', 'sd'] },
    { name: 'language', options: ['vf', 'vfq', 'multi', 'vostfr', 'vo'] },
    { name: 'source', options: ['bluray', 'web', 'hdtv', 'dvd'] },
    { name: 'codec', options: ['x265', 'x264', 'av1'] },
    { name: 'audio', options: ['atmos', 'dts', '51', 'aac', 'flac', 'mp3'] },
    { name: 'hdr', options: ['hdr', 'dv', '10bit'] },
    { name: 'kind', options: ['', 'episode', 'saison'], single: true },
    { name: 'added_days', options: ['', '1', '7', '30', '365'], single: true },
    { name: 'owner', options: ['', 'moi', 'autres'], single: true },
    { name: 'origins', options: ['archive', 'pair', 'perso'] },
    { name: 'licence', options: ['domaine', 'cc', 'libre'] },
    { name: 'fiche', options: ['with_image', 'with_description'] },
];

/** Tri : un critère par ligne, deux sens au choix. */
const SORT_ROWS = [
    ['added', 'recent', 'ancien'], ['title', 'titre', 'titre_desc'],
    ['year', 'annee', 'annee_asc'], ['size', 'taille', 'taille_asc'],
];

/** Raccourcis qui remplissent deux champs d'un coup (années, tailles en Mo). */
const YEAR_PRESETS = (now) => [
    ['thisYear', now, now], ['lastYear', now - 1, now - 1], ['last5', now - 4, now],
    ['2020s', 2020, 2029], ['2010s', 2010, 2019], ['2000s', 2000, 2009],
    ['1990s', 1990, 1999], ['before1990', null, 1989],
];
const SIZE_PRESETS = [
    ['xs', null, 700], ['s', 700, 2048], ['m', 2048, 8192], ['l', 8192, 20480], ['xl', 20480, null],
];

export function buildFilterPanel(form) {
    const section = (key, ...body) => el('fieldset', { class: 'fgroup', dataset: { group: key } },
        el('legend', { class: 'fgroup__title', text: t(`flt.${key}`) }), ...body);
    const column = (key, ...groups) => el('div', { class: 'fpanel__col' },
        el('h3', { class: 'fpanel__col-title', text: t(`flt.col.${key}`) }), ...groups);

    const number = (name, min, max) => el('input', {
        class: 'input', type: 'number', name, min, max, inputmode: 'numeric', 'aria-label': t(`flt.${name}`), placeholder: t(`flt.${name}`),
    });

    /**
     * Raccourcis exclusifs (« Toutes », « Cette année »…, « Personnaliser ») :
     * le raccourci actif se lit dans les deux champs, qui ne se montrent que
     * pour une plage personnalisée.
     */
    const rangeChoice = (key, list, minName, maxName, prefix, limit) => {
        const range = el('div', { class: 'frange', hidden: true },
            number(minName, 0, limit), el('span', { text: '–' }), number(maxName, 0, limit));
        let custom = false;
        const all = [['all', null, null], ...list, ['custom']];
        const value = (name) => form.elements[name].value;
        const matches = ([, lo, hi]) => value(minName) === String(lo ?? '') && value(maxName) === String(hi ?? '');
        const buttons = all.map((preset) => el('button', {
            class: 'fchip', type: 'button', text: t(`${prefix}.${preset[0]}`), 'aria-pressed': 'false',
            onclick: () => {
                custom = preset[0] === 'custom';
                if (!custom) {
                    form.elements[minName].value = preset[1] ?? '';
                    form.elements[maxName].value = preset[2] ?? '';
                }
                form.dispatchEvent(new Event('input', { bubbles: true }));
                if (custom) range.querySelector('input').focus();
            },
        }));
        const sync = () => {
            const found = custom ? -1 : all.findIndex((p) => p[0] !== 'custom' && matches(p));
            const showRange = found < 0;
            range.hidden = !showRange;
            buttons.forEach((b, i) => b.setAttribute('aria-pressed', String(showRange ? all[i][0] === 'custom' : i === found)));
        };
        form.addEventListener('input', sync);
        form.addEventListener('reset', () => { custom = false; setTimeout(sync); });
        queueMicrotask(sync);
        return section(key, el('div', { class: 'fchips' }, buttons), range);
    };

    const sortRows = section('sort', el('div', { class: 'fsort' }, SORT_ROWS.map(([key, first, second]) =>
        el('div', { class: 'fsort__row' },
            el('span', { class: 'fsort__label', text: t(`flt.sortBy.${key}`) }),
            el('span', { class: 'fsort__dirs' }, [first, second].map((value) => el('label', { class: 'fsort__dir' },
                el('input', { class: 'fchip__input', type: 'radio', name: 'sort', value, checked: value === 'recent' }),
                el('span', { text: t(`flt.dir.${value}`) }))))))));

    const chips = ({ name, options, single }) => section(name, el('div', { class: 'fchips' }, options.map((value) =>
        el('label', { class: 'fchip' },
            el('input', {
                class: 'fchip__input', type: single ? 'radio' : 'checkbox',
                name: name === 'fiche' ? value : name, value: name === 'fiche' ? 'on' : value,
                checked: single && value === '',
            }),
            el('span', { text: t(`flt.${name}.${value || 'all'}`) })))));

    const text = (name) => el('input', { class: 'input', type: 'text', name, maxlength: 120, placeholder: t(`flt.${name}.hint`), 'aria-label': t(`flt.${name}`) });

    const year = new Date().getFullYear();
    const byName = Object.fromEntries(CHIP_GROUPS.map((g) => [g.name, chips(g)]));
    form.replaceChildren(
        el('header', { class: 'fpanel__head' },
            icon('filter', 'icon--sm'),
            el('h2', { class: 'fpanel__title', text: t('cat.filters') }),
            el('span', { class: 'fpanel__active', dataset: { filterActive: '' } })),
        el('div', { class: 'fpanel__body' },
            el('div', { class: 'fpanel__wide' }, byName.owner),
            column('order',
                sortRows,
                rangeChoice('years', YEAR_PRESETS(year), 'year_min', 'year_max', 'flt.years', 2100),
                byName.added_days,
                rangeChoice('size', SIZE_PRESETS, 'size_min_mb', 'size_max_mb', 'flt.size', 10_000_000)),
            column('file',
                byName.quality, byName.language, byName.source, byName.codec, byName.audio, byName.hdr),
            column('content',
                byName.kind, byName.fiche, byName.origins, byName.licence,
                section('publisher', text('publisher')),
                section('exclude', text('exclude')),
                section('adult', el('select', { class: 'input select', name: 'adult', dataset: { catAdult: '' }, 'aria-label': t('flt.adult') },
                    new Option(t('flt.adult.masque'), 'masque'), new Option(t('flt.adult.affiche'), 'affiche'))))),
        el('footer', { class: 'fpanel__foot' },
            el('button', { class: 'btn btn--ghost btn--sm', type: 'reset' }, icon('refresh', 'icon--sm'), t('flt.reset')),
            el('button', { class: 'btn btn--primary btn--sm', type: 'button', dataset: { filterClose: '' }, text: t('flt.show') })));
}

/** Ce que le panneau ajoute à la requête de recherche. */
export function readFilters(form) {
    const data = new FormData(form);
    const int = (name, min, max) => {
        const v = Number.parseInt(data.get(name), 10);
        return Number.isFinite(v) && v >= min && v <= max ? v : null;
    };
    const many = (name) => data.getAll(name).map(String);
    return {
        sort: SORTS.includes(data.get('sort')) ? data.get('sort') : 'recent',
        year_min: int('year_min', 1800, 2100),
        year_max: int('year_max', 1800, 2100),
        size_min_mb: int('size_min_mb', 1, 10_000_000),
        size_max_mb: int('size_max_mb', 1, 10_000_000),
        added_days: int('added_days', 1, 3650),
        kind: data.get('kind') || null,
        owner: data.get('owner') || null,
        publisher: String(data.get('publisher') ?? '').trim(),
        exclude: String(data.get('exclude') ?? '').trim(),
        with_image: data.has('with_image'),
        with_description: data.has('with_description'),
        ...Object.fromEntries(['quality', 'language', 'source', 'codec', 'audio', 'hdr', 'origins', 'licence'].map((n) => [n, many(n)])),
    };
}

/** Nombre de filtres actifs (le tri compte s'il n'est pas celui par défaut). */
export function countActive(form) {
    const q = readFilters(form);
    return Object.entries(q).reduce((n, [key, v]) => {
        if (key === 'sort') return n + (v !== 'recent' ? 1 : 0);
        // Une plage (années, taille) compte pour un seul filtre.
        if (key === 'year_max' || key === 'size_max_mb') return n + (v !== null && q[key.replace('max', 'min')] === null ? 1 : 0);
        if (Array.isArray(v)) return n + v.length;
        return n + (v === null || v === '' || v === false ? 0 : 1);
    }, 0);
}

/** Ouvre et ferme le panneau des filtres ; le bouton compte les filtres actifs. */
export function bindFilterPopover(root, form) {
    const toggle = root.querySelector('[data-filter-toggle]');
    const count = root.querySelector('[data-filter-count]');
    const setOpen = (open) => {
        form.hidden = !open;
        toggle.setAttribute('aria-expanded', String(open));
    };
    const active = form.querySelector('[data-filter-active]');
    const showCount = () => {
        const n = countActive(form);
        count.textContent = String(n);
        count.hidden = n === 0;
        active.textContent = n ? t('flt.active', { n }) : '';
    };
    toggle.addEventListener('click', () => setOpen(form.hidden));
    form.querySelector('[data-filter-close]')?.addEventListener('click', () => setOpen(false));
    document.addEventListener('pointerdown', (event) => {
        if (!form.hidden && !root.contains(event.target)) setOpen(false);
    });
    document.addEventListener('keydown', (event) => {
        if (event.key === 'Escape' && !form.hidden) {
            setOpen(false);
            toggle.focus();
        }
    });
    form.addEventListener('input', showCount);
    showCount();
}

const MODES = ['affiches', 'grandes', 'vitrine', 'mur', 'liste', 'details'];
const MODE_KEY = 'veldra.catalogue.mode';

/** Façons d'afficher la grille ; le choix est gardé sur ce PC. */
export function bindViewModes(root, grid, onChange) {
    const apply = (mode) => {
        const current = MODES.includes(mode) ? mode : 'affiches';
        for (const m of MODES) grid.classList.toggle(`posters--${m}`, m === current);
        root.querySelectorAll('[data-mode]').forEach((b) => b.setAttribute('aria-checked', String(b.dataset.mode === current)));
        prefs.set(MODE_KEY, current);
        onChange(current);
    };
    root.addEventListener('click', (event) => {
        const button = event.target.closest('[data-mode]');
        if (button) apply(button.dataset.mode);
    });
    apply(prefs.get(MODE_KEY));
}

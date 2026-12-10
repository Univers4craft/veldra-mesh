/**
 * Mes partages : recherche, filtres (catégorie, état), tris et affichage
 * en liste, en affiches ou en vitrine façon catalogue. Les affiches viennent
 * des infos trouvées pour chaque partage (TMDB…), déjà dans l'état du service.
 */
import { CATEGORIES, poster, setImage } from './catalogue-cards.js';
import { renderShowcase } from './catalogue-showcase.js';
import { t } from './i18n.js';
import { el, formatBytes, prefs } from './ui.js';

const MODES = ['liste', 'affiches', 'vitrine'];
const STATUSES = ['', 'partage', 'preparation', 'erreur', 'wanted'];
const SORTS = ['recent', 'name', 'size', 'year', 'status'];
const PREFS_KEY = 'veldra.shares.view';

/**
 * Relie la barre d'outils. `onChange` est appelé quand l'utilisateur change
 * un filtre, un tri ou l'affichage.
 */
export function sharesBrowser(view, { onChange, open }) {
    const tools = view.querySelector('[data-shares-tools]');
    const search = view.querySelector('[data-shares-search]');
    const category = view.querySelector('[data-shares-category]');
    const status = view.querySelector('[data-shares-status]');
    const sort = view.querySelector('[data-shares-sort]');
    const modes = view.querySelector('[data-shares-modes]');
    const list = view.querySelector('[data-shares-list]');
    const posters = view.querySelector('[data-shares-posters]');
    const showcase = view.querySelector('[data-shares-showcase]');
    const noMatch = view.querySelector('[data-shares-nomatch]');

    const saved = prefs.getJson(PREFS_KEY, {});
    const state = {
        mode: MODES.includes(saved.mode) ? saved.mode : 'liste',
        sort: SORTS.includes(saved.sort) ? saved.sort : 'recent',
        status: '',
        category: '',
        text: '',
    };
    let lastKey = '';

    const fill = () => {
        status.replaceChildren(...STATUSES.map((s) => new Option(t(s ? `shares.filter.${s}` : 'shares.filter.all'), s, false, s === state.status)));
        sort.replaceChildren(...SORTS.map((s) => new Option(t(`shares.sort.${s}`), s, false, s === state.sort)));
    };
    fill();
    const changed = () => {
        prefs.setJson(PREFS_KEY, { mode: state.mode, sort: state.sort });
        lastKey = '';
        onChange();
    };
    search.addEventListener('input', () => { state.text = search.value.trim().toLowerCase(); changed(); });
    category.addEventListener('change', () => { state.category = category.value; changed(); });
    status.addEventListener('change', () => { state.status = status.value; changed(); });
    sort.addEventListener('change', () => { state.sort = sort.value; changed(); });
    modes.addEventListener('click', (event) => {
        const btn = event.target.closest('[data-mode]');
        if (!btn) return;
        state.mode = btn.dataset.mode;
        changed();
    });

    /** Seules les catégories présentes sont proposées. */
    function fillCategories(items) {
        const present = CATEGORIES.filter((c) => items.some((i) => i.category === c));
        if (state.category && !present.includes(state.category)) state.category = '';
        const key = present.join(',');
        if (category.dataset.key === key) return;
        category.dataset.key = key;
        category.replaceChildren(new Option(t('shares.filter.allCategories'), ''),
            ...present.map((c) => new Option(t(`category.${c}`), c, false, c === state.category)));
    }

    function pick(items) {
        const out = items.filter((i) => (!state.category || i.category === state.category)
            && (!state.status || (state.status === 'wanted' ? i.wanted : i.status === state.status))
            && (!state.text || i.search.includes(state.text)));
        const byName = (a, b) => a.title.localeCompare(b.title, undefined, { sensitivity: 'base', numeric: true });
        const cmp = {
            recent: (a, b) => b.order - a.order,
            name: byName,
            size: (a, b) => b.size - a.size || byName(a, b),
            year: (a, b) => (b.year ?? 0) - (a.year ?? 0) || byName(a, b),
            status: (a, b) => STATUSES.indexOf(a.status) - STATUSES.indexOf(b.status) || byName(a, b),
        }[state.sort];
        return out.sort(cmp);
    }

    /**
     * Affiche `items` (voir `shareItem`) ; `row(item)` rend une ligne de la
     * liste. Les affiches ne sont refaites que si quelque chose a changé.
     */
    function render(items, row) {
        tools.hidden = items.length === 0;
        fillCategories(items);
        modes.querySelectorAll('[data-mode]').forEach((b) => b.setAttribute('aria-checked', String(b.dataset.mode === state.mode)));
        const shown = pick(items);
        noMatch.hidden = items.length === 0 || shown.length > 0;
        list.hidden = state.mode !== 'liste';
        posters.hidden = state.mode !== 'affiches';
        showcase.hidden = state.mode !== 'vitrine';
        if (state.mode === 'liste') {
            list.replaceChildren(...shown.map(row));
            lastKey = '';
            return;
        }
        const key = state.mode + JSON.stringify(shown.map((i) => [i.id, i.status, i.pct, i.wanted, i.hasHex]));
        if (key === lastKey) return;
        lastKey = key;
        const makeCard = (item) => card(item, open);
        if (state.mode === 'affiches') {
            posters.replaceChildren(...shown.map(makeCard));
            return;
        }
        const hexes = new Map(shown.map((i) => [i.id, i.hex]));
        const images = { observe: (node) => { const hex = hexes.get(node.dataset.listingId); if (hex) setImage(node, hex); } };
        renderShowcase(showcase, shown, { byGenre: false, makeCard, open, images });
    }

    return { render };
}

/** Un partage tel que l'affichent la liste et la vitrine. */
export function shareItem(share, state, order) {
    const name = share.title || share.path.split(/[\\/]/).filter(Boolean).pop() || share.path;
    const status = state?.status ?? 'preparation';
    const total = state?.total_bytes || 0;
    const items = state?.items;
    let pct = status === 'preparation' && total > 0 ? Math.floor(((state.done_bytes || 0) / total) * 100) : null;
    // Bibliothèque : avancement en nombre d'éléments prêts.
    if (items) pct = status === 'preparation' && items.total > 0 ? Math.floor(((items.shared + items.errors) / items.total) * 100) : null;
    const info = state?.info ?? null;
    return {
        id: state?.info_hash || share.path,
        hash: state?.info_hash || '',
        share,
        state,
        order,
        title: name,
        category: share.category,
        year: info?.year ?? null,
        subtitle: info?.original_title && info.original_title !== name ? info.original_title : null,
        genres: [],
        has_image: Boolean(info?.poster_hex),
        hasHex: Boolean(info?.poster_hex),
        hex: info?.poster_hex ?? null,
        size: total,
        status,
        pct,
        wanted: Boolean(state?.wanted),
        search: `${name} ${share.path} ${info?.original_title ?? ''}`.toLowerCase(),
    };
}

function statusText(item) {
    if (item.wanted) return t('shares.filter.wanted');
    if (item.pct !== null) return `${t(item.share.torrent ? 'shares.status.verification' : 'shares.status.preparation')} ${item.pct} %`;
    return t(`shares.status.${item.status}`);
}

function card(item, open) {
    const meta = [item.year, t(`category.${item.category}`), item.size ? formatBytes(item.size) : null].filter(Boolean).join(' · ');
    return el('button', {
        class: 'poster-card share-card', type: 'button', dataset: { listingId: item.id, status: item.status }, onclick: () => open(item),
    },
    poster(item.category, item.title, item.hex),
    el('span', { class: 'poster-card__info' },
        el('span', { class: 'poster-card__title', text: item.title }),
        el('span', { class: 'poster-card__tags' },
            el('span', { class: `share-badge share-badge--${item.wanted ? 'wanted' : item.status}`, text: statusText(item) })),
        el('span', { class: 'poster-card__meta', text: meta })));
}

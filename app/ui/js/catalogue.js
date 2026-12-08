/**
 * Catalogue : onglets par catégorie avec compteurs, recherche (barre du
 * haut), filtres d'année, tri, grille d'affiches et fiche détaillée.
 * Tout le contenu des fiches vient du réseau : il passe par `el()`, jamais
 * par du HTML.
 */
import { api } from './api.js';
import { bindFilterPopover, bindViewModes, buildFilterPanel, readFilters } from './catalogue-filters.js';
import { CATEGORIES, card, lazyImages, originLabel, poster, spread } from './catalogue-cards.js';
import { ficheChat } from './fiche-chat.js';
import { ficheExtras } from './fiche-extras.js';
import { ficheReviews } from './fiche-reviews.js';
import { renderShowcase } from './catalogue-showcase.js';
import { seedboxButton } from './seedbox.js';
import { locale, t } from './i18n.js';
import { bindDialog, debounce, el, errorMessage, formatBytes, formatDate, icon, toast } from './ui.js';
import { executablesCheck } from './fiche-executables.js';
import { healthWithRecheck } from './fiche-recheck.js';
import { genreTags, healthPill, nfoBlock, publisherBlock, variantTags } from './fiche-parts.js';
import { followButton } from './channels.js';
import { laterButton, laterIds, laterMark } from './later.js';
import { ficheCopies } from './fiche-copies.js';

export { CATEGORIES, episodeBadge, poster } from './catalogue-cards.js';
const PAGE = 50;
/** En dessous, la recherche part aussi chez les autres Veldra. */
const FEW = 20;
/** Même question pas reposée aux autres Veldra avant 2 minutes. */
const ASK_AGAIN_AFTER = 2 * 60_000;

/** Remplit une liste déroulante avec les catégories, traduites. */
export function fillCategories(select, selected = 'film') {
    select.replaceChildren(...CATEGORIES.map((c) => new Option(t(`category.${c}`), c, false, c === selected)));
}

export function initCatalogue() {
    const view = document.querySelector('[data-view="catalogue"]');
    const grid = view.querySelector('[data-cat-grid]');
    const chips = view.querySelector('[data-cat-chips]');
    const genres = view.querySelector('[data-cat-genres]');
    const filters = view.querySelector('[data-cat-filters]');
    const more = view.querySelector('[data-cat-more]');
    const showcase = view.querySelector('[data-cat-showcase]');
    const search = document.querySelector('[data-search]');
    const dialog = document.getElementById('fiche-dialog');
    bindDialog(dialog);

    const state = {
        category: null, genre: null, query: '', offset: 0, loaded: false, request: 0, later: false,
        mode: 'affiches', items: [], memo: { recent: [], waiting: [] }, work: null,
    };
    // « Voir tous les torrents de la série » : bandeau au-dessus de la grille.
    const workBar = el('div', { class: 'cat-work', hidden: true });
    genres.after(workBar);
    document.addEventListener('catalogue:work', (event) => {
        dialog.close();
        const { work, title } = event.detail;
        if (!work) {
            search.value = title;
            search.dispatchEvent(new Event('input', { bubbles: true }));
            return;
        }
        state.work = { work, title };
        state.genre = null;
        location.hash = 'catalogue';
        showWork();
        load();
    });
    function showWork() {
        workBar.hidden = !state.work;
        if (!state.work) return workBar.replaceChildren();
        workBar.replaceChildren(
            el('span', { class: 'cat-work__text', text: t('cat.workShown', { title: state.work.title }) }),
            el('button', { class: 'btn btn--ghost btn--sm', type: 'button', onclick: () => { state.work = null; showWork(); load(); } },
                icon('close', 'icon--sm'), t('cat.workClear')));
    }

    // Ouvrir une fiche depuis une autre vue (un téléchargement, par exemple).
    document.addEventListener('fiche:open', (event) => {
        location.hash = 'catalogue';
        openFiche(dialog, event.detail);
    });
    const images = lazyImages(document.getElementById('content'));

    buildFilterPanel(filters);
    function query() {
        return {
            ...readFilters(filters),
            category: state.category,
            genre: state.genre,
            query: state.query,
            work: state.work?.work ?? null,
            // « À voir plus tard » : seulement les fiches gardées (aucune → rien).
            ...(state.later ? { ids: laterIds().length ? laterIds() : ['-'] } : {}),
            offset: state.offset,
            limit: PAGE,
        };
    }

    async function load(append = false) {
        state.offset = append ? state.offset + PAGE : 0;
        const ticket = ++state.request;
        try {
            const result = await api.catalogueSearch(query());
            if (ticket !== state.request) return; // une recherche plus récente a pris le relais
            renderChips(chips, result.counts, state.category, state.later);
            renderGenres(genres, result.genres ?? [], state.genre, result.total);
            lastCounts = JSON.stringify([result.counts, result.genres, result.total]);
            if (!append) state.memo = { recent: [], waiting: [] };
            const last = state.offset + result.items.length >= result.total;
            const items = spread(result.items, state.memo, last);
            state.items = append ? [...state.items, ...items] : items;
            const cards = items.map(makeCard);
            if (append) grid.append(...cards);
            else grid.replaceChildren(...cards);
            if (state.mode === 'vitrine') drawShowcase();
            more.hidden = last;
            view.querySelector('[data-cat-empty]').hidden = result.total > 0;
            showSummary(result);
            showSuggestion(result.suggestion);
            state.loaded = true;
            if (!append) askOthers(result);
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    }

    /**
     * Recherche chez les autres Veldra : quand la recherche trouve peu de
     * fiches ici, la question part chez une vingtaine de Veldra connectés.
     * Les fiches reçues entrent au catalogue et la grille est relue.
     */
    const asked = new Map();
    let remote = { key: '', text: '' };
    let lastResult = null;
    function remoteKey() {
        return `${state.query.trim().toLowerCase()}\u0000${state.category ?? ''}`;
    }
    function showSummary(result) {
        lastResult = result;
        const note = remote.key === remoteKey() && remote.text ? ` · ${remote.text}` : '';
        view.querySelector('[data-cat-summary]').textContent =
            summary(result.total, state.query) + (result.offline ? ` · ${t('cat.offline')}` : '') + note;
    }
    function setRemote(key, text) {
        remote = { key, text };
        if (lastResult) showSummary(lastResult);
    }
    async function askOthers(result) {
        const q = state.query.trim();
        if (result.offline || state.work || q.length < 2 || result.total >= FEW) return;
        const key = remoteKey();
        if (Date.now() - (asked.get(key) ?? 0) < ASK_AGAIN_AFTER) return;
        asked.set(key, Date.now());
        setRemote(key, t('cat.remoteAsking'));
        try {
            const r = await api.catalogueRemoteSearch({ query: q, category: state.category });
            if (r.skipped) {
                // Trop tôt ou une autre recherche en cours : reposée au prochain essai.
                if (r.skipped !== 'deja-posee') asked.delete(key);
                if (remote.key === key) setRemote(key, '');
                return;
            }
            const text = !r.asked ? t('cat.remoteNobody')
                : r.added > 0 ? t(r.added === 1 ? 'cat.remoteFoundOne' : 'cat.remoteFound', { n: r.added, peers: r.answered })
                    : t('cat.remoteNone', { peers: r.answered });
            setRemote(key, text);
            if (r.added > 0 && key === remoteKey()) load();
        } catch {
            asked.delete(key);
            if (remote.key === key) setRemote(key, '');
        }
    }

    /**
     * Met à jour les chiffres (onglets, genres, total) sans toucher à la
     * grille : rien ne clignote, l'affichage reste où il est. Seuls les
     * éléments dont le chiffre a changé sont redessinés.
     */
    let lastCounts = '';
    async function refreshCounts() {
        if (!state.loaded || view.hidden) return;
        const ticket = state.request;
        try {
            const result = await api.catalogueSearch({ ...query(), offset: 0, limit: 1 });
            if (ticket !== state.request) return; // une recherche a eu lieu entre-temps
            const counts = JSON.stringify([result.counts, result.genres, result.total]);
            if (counts === lastCounts) return;
            lastCounts = counts;
            renderChips(chips, result.counts, state.category, state.later);
            renderGenres(genres, result.genres ?? [], state.genre, result.total);
            more.hidden = state.offset + PAGE >= result.total;
            view.querySelector('[data-cat-empty]').hidden = result.total > 0 || grid.children.length > 0;
            showSummary(result);
        } catch {
            /* service indisponible : nouvel essai au prochain tour */
        }
    }
    setInterval(refreshCounts, 30_000);

    chips.addEventListener('click', (event) => {
        const chip = event.target.closest('[data-category], [data-later]');
        if (!chip) return;
        state.later = 'later' in chip.dataset;
        state.category = state.later ? null : chip.dataset.category || null;
        state.genre = null;
        load();
    });
    genres.addEventListener('click', (event) => {
        const chip = event.target.closest('[data-genre]');
        if (!chip) return;
        state.genre = chip.dataset.genre || null;
        load();
    });
    filters.addEventListener('input', debounce(() => load(), 300));
    bindFilterPopover(view.querySelector('[data-filter-pop]'), filters);
    filters.addEventListener('submit', (event) => event.preventDefault());
    // Réinitialiser garde le réglage du contenu X, qui n'est pas un filtre.
    filters.addEventListener('reset', () => {
        const keep = filters.elements.adult.value;
        setTimeout(() => {
            filters.elements.adult.value = keep;
            filters.dispatchEvent(new Event('input', { bubbles: true }));
        });
    });
    more.addEventListener('click', () => load(true));

    // « Vouliez-vous dire… ? » : un clic relance la recherche sur ce titre.
    const suggest = view.querySelector('[data-cat-suggest]');
    const showSuggestion = (title) => {
        suggest.hidden = !title;
        suggest.textContent = title ? t('cat.didYouMean', { title }) : '';
        suggest.dataset.title = title ?? '';
    };
    suggest.addEventListener('click', () => {
        search.value = suggest.dataset.title;
        search.dispatchEvent(new Event('input', { bubbles: true }));
    });
    const makeCard = (item) => {
        const node = card(item, () => openFiche(dialog, item.id), images);
        node.append(laterMark(item));
        return node;
    };
    const drawShowcase = () => renderShowcase(showcase, state.items, {
        byGenre: Boolean(state.category), makeCard, images, open: (item) => openFiche(dialog, item.id),
    });
    bindViewModes(view.querySelector('[data-cat-modes]'), grid, (mode) => {
        state.mode = mode;
        grid.hidden = mode === 'vitrine';
        showcase.hidden = mode !== 'vitrine';
        if (mode === 'vitrine') drawShowcase();
        else showcase.replaceChildren();
    });

    const onSearch = debounce(() => {
        state.query = search.value.trim();
        if (location.hash !== '#catalogue') location.hash = 'catalogue';
        load();
    }, 250);
    search.addEventListener('input', onSearch);

    // Contenu X : même réglage que dans Réglages, modifiable sur place.
    const adult = filters.elements.adult;
    const showAdultSetting = (s) => { adult.value = s.hide_adult ? 'masque' : 'affiche'; };
    adult.addEventListener('change', async () => {
        try {
            const current = await api.settings();
            const saved = await api.saveSettings({ ...current, hide_adult: adult.value === 'masque' });
            document.dispatchEvent(new CustomEvent('settings:changed', { detail: saved }));
            load();
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    });
    document.addEventListener('settings:changed', (event) => showAdultSetting(event.detail));
    api.settings().then(showAdultSetting).catch(() => {});

    document.addEventListener('view:show', (event) => {
        if (event.detail !== 'catalogue') return;
        if (!state.loaded) load();
        else refreshCounts();
    });
    document.addEventListener('catalogue:changed', () => { state.loaded = false; });
    // « Voir » d'une alerte : ses mots, dans sa catégorie.
    document.addEventListener('catalogue:search', (event) => {
        state.later = false;
        state.work = null;
        showWork();
        state.category = event.detail.category ?? null;
        state.genre = null;
        search.value = event.detail.query;
        search.dispatchEvent(new Event('input', { bubbles: true }));
    });
    document.addEventListener('catalogue:later', () => {
        state.later = true;
        state.category = null;
        state.genre = null;
        load();
    });
    document.addEventListener('later:changed', () => {
        if (state.later) load();
        else chips.querySelector('[data-later] .chip__count')?.replaceChildren(String(laterIds().length));
    });
    document.addEventListener('catalogue:reload', () => load());
    document.addEventListener('catalogue:synced', refreshCounts);
}

function summary(total, query) {
    if (query) return t(total === 1 ? 'cat.resultsOne' : 'cat.results', { n: total, q: query });
    return t(total === 1 ? 'cat.totalOne' : 'cat.total', { n: total });
}

function renderChips(container, counts, active, later = false) {
    const map = new Map(counts);
    const all = counts.reduce((sum, [, n]) => sum + n, 0);
    const chip = (value, label, n) => el('button', {
        class: 'chip',
        type: 'button',
        'aria-pressed': String(!later && (value || null) === active),
        dataset: { category: value },
    }, label, el('span', { class: 'chip__count', text: n.toLocaleString(locale()) }));
    const saved = laterIds().length;
    container.replaceChildren(
        el('button', { class: 'chip chip--later', type: 'button', 'aria-pressed': String(later), dataset: { later: '' } },
            icon('bookmark', 'icon--sm'), t('later.tab'), el('span', { class: 'chip__count', text: saved.toLocaleString(locale()) })),
        chip('', t('cat.all'), all),
        ...CATEGORIES.map((c) => chip(c, t(`category.${c}`), map.get(c) ?? 0)),
    );
}

/** Sous-catégories de la catégorie choisie, avec leurs compteurs. */
function renderGenres(container, genres, active, total) {
    container.hidden = genres.length === 0;
    if (container.hidden) return;
    const chip = (value, label, n) => el('button', {
        class: 'chip chip--sm',
        type: 'button',
        'aria-pressed': String((value || null) === active),
        dataset: { genre: value },
    }, label, n !== null && el('span', { class: 'chip__count', text: n.toLocaleString(locale()) }));
    container.replaceChildren(
        chip('', t('cat.allGenres'), active ? null : total),
        ...genres.map(([g, n]) => chip(g, t(`genre.${g}`), n)),
    );
}

async function openFiche(dialog, id) {
    const body = dialog.querySelector('[data-fiche-body]');
    try {
        const f = await api.catalogueFiche(id);
        dialog.querySelector('.modal__title').textContent = t(`category.${f.category}`);
        body.replaceChildren(ficheView(f));
        if (!dialog.open) dialog.showModal();
    } catch (err) {
        toast(errorMessage(err), 'error');
    }
}

/** Attente entre deux questions au service pendant la récupération. */
const TORRENT_FILE_POLL_MS = 1500;
const TORRENT_FILE_ERRORS = ['aucun_pair', 'prive', 'lien'];

/**
 * « Générer un .torrent » : le service récupère les métadonnées (fichier
 * local, moteur, ou pairs du DHT), puis « Enregistrer sous » s'ouvre.
 */
function torrentFileButton(f) {
    const label = el('span', { text: t('cat.torrentFile') });
    const button = el('button', { class: 'btn btn--ghost btn--block', type: 'button' }, icon('magnet', 'icon--sm'), label);
    if (!f.magnet) button.disabled = true;
    button.addEventListener('click', async () => {
        button.disabled = true;
        button.setAttribute('aria-busy', 'true');
        label.textContent = t('cat.torrentFileFetching');
        try {
            for (;;) {
                const r = await api.torrentFile(f.magnet);
                if (r.state === 'recherche') {
                    if (!button.isConnected) return;
                    await new Promise((resolve) => { setTimeout(resolve, TORRENT_FILE_POLL_MS); });
                    continue;
                }
                if (r.state === 'enregistre') toast(t('cat.torrentFileSaved', { path: r.path }));
                else if (r.state === 'erreur') {
                    const known = TORRENT_FILE_ERRORS.includes(r.code);
                    toast(known ? t(`cat.torrentFileError.${r.code}`) : t('cat.torrentFileError.moteur', { detail: r.detail || '' }), 'error');
                }
                return;
            }
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            button.disabled = false;
            button.removeAttribute('aria-busy');
            label.textContent = t('cat.torrentFile');
        }
    });
    return button;
}

/**
 * « Masquer tout de ce partageur » : sur une fiche reçue d'un autre
 * utilisateur. Deux clics (le second confirme) ; Réglages › Catalogue
 * permet de revenir en arrière.
 */
function maskButton(f) {
    if (f.origin !== 'pair' || !f.publisher) return null;
    const label = el('span', { text: t('cat.mask', { name: f.publisher_name }) });
    const button = el('button', { class: 'btn btn--ghost btn--sm btn--block', type: 'button' }, icon('shield', 'icon--sm'), label);
    let armed = false;
    button.addEventListener('click', async () => {
        if (!armed) {
            armed = true;
            label.textContent = t('cat.maskConfirm', { name: f.publisher_name });
            return;
        }
        button.disabled = true;
        try {
            const r = await api.catalogueMask(f.publisher, f.publisher_name);
            toast(t('cat.masked', { name: f.publisher_name, n: r.removed ?? 0 }));
            button.closest('dialog')?.close();
            document.dispatchEvent(new Event('catalogue:changed'));
            document.dispatchEvent(new Event('catalogue:reload'));
        } catch (err) {
            toast(errorMessage(err), 'error');
            button.disabled = false;
        }
    });
    return button;
}

/** Ligne sous le titre : année, durée, saison, version, taille. */
function metaLine(f) {
    const d = f.details ?? {};
    const bits = [f.year, d.duree, d.saison && t('fiche.season', { n: d.saison }), d.episodes && t('fiche.episodes', { n: d.episodes }),
        d.version && t('fiche.version', { v: d.version }), d.artiste, d.auteur, f.size_bytes ? formatBytes(f.size_bytes) : null].filter(Boolean);
    return el('div', { class: 'fp-meta' }, bits.map((b) => el('span', { text: String(b) })));
}

const box = (title, ...body) => {
    const content = body.flat().filter(Boolean);
    if (!content.length) return null;
    return el('section', { class: 'fb-card' }, title && el('h4', { class: 'fb-card__title' }, title), ...content);
};

/**
 * Fiche « tableau de bord » : tout visible d'un coup, en trois colonnes.
 * À gauche l'affiche et les actions ; au centre la présentation, les
 * détails, le NFO et le salon ; à droite la santé, le partageur et les
 * avis.
 */
function ficheView(f) {
    const rows = [];
    const row = (label, value) => {
        if (value === null || value === undefined || value === '') return;
        rows.push(el('dt', { text: label }), el('dd', { text: String(value) }));
    };
    for (const key of f.detail_keys) row(t(`detail.${key}`), f.details?.[key]);
    row(t('cat.size'), f.size_bytes ? formatBytes(f.size_bytes) : null);
    row(t('cat.licence'), f.licence);
    row(t('cat.published'), f.published_at ? formatDate(f.published_at) : null);

    const download = el('button', { class: 'btn btn--primary btn--block', type: 'button' }, icon('download', 'icon--sm'), t('cat.download'));
    if (!f.magnet) download.disabled = true;
    download.addEventListener('click', async () => {
        try {
            await api.torrentAdd(f.magnet);
            toast(t('dl.added', { name: f.title }));
            location.hash = 'telechargements';
            download.closest('dialog').close();
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    });

    const exeCheck = executablesCheck(f);

    const trailer = ['film', 'serie'].includes(f.category) && el('button', {
        class: 'btn btn--ghost btn--block', type: 'button',
        onclick: async () => {
            trailer.disabled = true;
            try {
                await api.trailerOpen(f.id, locale().slice(0, 2).toLowerCase());
            } catch (err) {
                toast(errorMessage(err), 'error');
            } finally {
                trailer.disabled = false;
            }
        },
    }, icon('play', 'icon--sm'), t('cat.trailer'));

    const allOfWork = ['film', 'serie'].includes(f.category) && el('button', {
        class: 'btn btn--ghost btn--block fiche__work', type: 'button',
        onclick: () => document.dispatchEvent(new CustomEvent('catalogue:work', {
            detail: { work: f.work ?? null, title: f.year ? `${f.title} (${f.year})` : f.title },
        })),
    }, icon('grid', 'icon--sm'), t(f.category === 'serie' ? 'cat.workSerie' : 'cat.workFilm'));

    const extras = ficheExtras(f);
    const owned = extras.pop();
    const actions = el('div', { class: 'fb-actions' },
        trailer, torrentFileButton(f), seedboxButton(f), exeCheck.button, allOfWork, ...extras);
    actions.querySelectorAll('.btn').forEach((b) => b.classList.add('btn--sm'));

    const head = el('header', { class: 'fb-head' },
        el('div', { class: 'fb-head__text' },
            el('h3', { class: 'fiche__title fb-title', text: f.title }),
            metaLine(f)),
        el('div', { class: 'fb-head__tags' }, variantTags(f), healthPill(f)));

    const left = el('div', { class: 'fb-col fb-col--left' },
        poster(f.category, f.title, f.image_hex), download, laterButton(f), actions, owned,
        !f.magnet && el('p', { class: 'field__help', text: t('cat.noLink') }));

    const center = el('div', { class: 'fb-col fb-col--center' },
        ficheCopies(f),
        exeCheck.result,
        box(null, f.description && el('p', { class: 'fiche__desc', text: f.description }), genreTags(f),
            f.tags?.length > 0 && el('div', { class: 'fiche__tags' }, f.tags.map((tag) => el('span', { class: 'badge badge--muted', text: tag })))),
        box(t('fiche.details'), rows.length > 0 && el('dl', { class: 'kv' }, rows)),
        box([icon('info', 'icon--sm'), t('fiche.nfo')], nfoBlock(f)),
        ficheChat(f));

    const right = el('div', { class: 'fb-col fb-col--right' },
        box(null, healthWithRecheck(f)),
        box(t('fiche.publisher'), publisherBlock(f, el('div', { class: 'channel-follow__group' }, followButton(f), maskButton(f)))),
        box(t('fiche.reviews'), ficheReviews(f, { titled: false })));

    return el('div', { class: 'fiche fiche-b' }, head, el('div', { class: 'fb-cols' }, left, center, right));
}

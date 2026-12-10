/**
 * Catalogue: tabs per category with counters, search (top
 * bar), year filters, sort, poster grid and listing details.
 * All the listing content comes from the network: it goes through `el()`, never
 * through HTML.
 */
import { SERVICE_BUSY, SERVICE_DOWN, api } from './api.js';
import { bindFilterPopover, bindViewModes, buildFilterPanel, readFilters } from './catalogue-filters.js';
import { CATEGORIES, card, lazyImages, originLabel, poster, spread } from './catalogue-cards.js';
import { listingChat } from './listing-chat.js';
import { listingExtras } from './listing-extras.js';
import { listingReviews } from './listing-reviews.js';
import { renderShowcase } from './catalogue-showcase.js';
import { downloadButton } from './destination.js';
import { locale, t } from './i18n.js';
import { bindDialog, debounce, el, errorMessage, formatBytes, formatDate, icon, toast } from './ui.js';
import { executablesCheck } from './listing-executables.js';
import { healthWithRecheck } from './listing-recheck.js';
import { genreTags, healthPill, nfoBlock, publisherBlock, variantTags } from './listing-parts.js';
import { followButton } from './channels.js';
import { laterButton, laterIds, laterMark } from './later.js';
import { listingCopies } from './listing-copies.js';
import { moreProgress, randomId, stepNow } from './catalogue-more.js';

export { CATEGORIES, episodeBadge, poster } from './catalogue-cards.js';
const PAGE = 50;
/** Below that, the search also goes to the other Veldra. */
const FEW = 20;
/** Same question not asked again to the other Veldra within 2 minutes. */
const ASK_AGAIN_AFTER = 2 * 60_000;
/** "Searching…" banner if this PC has not answered within this delay. */
const LOCAL_BUSY_AFTER = 150;
/** Service restarting: the grid waits for it at most… before reading the disk. */
const RESTART_WAIT_MS = 45_000;
/** Service overloaded (search of more than a minute): attempts before reading the disk. */
const BUSY_TRIES = 2;
/** New attempt after… */
const RETRY_MS = 2_000;
/** Reading of the current step during the wait, every… */
const STEP_POLL_MS = 500;
/** The waiting time is displayed beyond… */
const SHOW_SECONDS_AFTER = 3_000;
/** Response ignored: a more recent search took over. */
const STALE = Symbol('stale');
/** During the search on the other Veldra, the grid is reread at this rate. */
const REMOTE_REFRESH = 1500;
/** Extended rereading while received listings are still entering the catalogue. */
const REMOTE_TAIL = 20_000;
/**
 * Typing pause before searching. One or two letters find
 * tens of thousands of listings (several seconds on a large
 * catalogue): we wait a bit longer, the rest often arrives.
 */
const TYPING_PAUSE = 250;
const SHORT_TYPING_PAUSE = 700;

/** Fills a dropdown with the categories, translated. */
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
    const dialog = document.getElementById('listing-dialog');
    bindDialog(dialog);

    const state = {
        category: null, genre: null, query: '', offset: 0, loaded: false, request: 0, later: false,
        mode: 'affiches', items: [], memo: { recent: [], waiting: [] }, work: null,
    };
    // "See all the torrents of the series": banner above the grid.
    const workBar = el('div', { class: 'cat-work', hidden: true });
    genres.after(workBar);
    // Search in progress (on this PC, then on the other Veldra): animated
    // banner above the grid, so that it is visible that it is searching.
    const busyText = el('span', { class: 'cat-busy__text' });
    const busyHint = el('span', { class: 'cat-busy__hint' });
    const busyBar = el('div', { class: 'cat-busy', role: 'status', 'aria-live': 'polite', hidden: true },
        el('span', { class: 'cat-busy__spin', 'aria-hidden': 'true' }), busyText, busyHint);
    workBar.after(busyBar);
    /**
     * `remote`: the current question on the other Veldra (its key), otherwise '';
     * `detail`: what the service is doing during a slow search ({ text, hint }).
     */
    const busy = { local: false, remote: '', detail: null };
    function showBusy() {
        const remoteOn = Boolean(busy.remote) && busy.remote === remoteKey();
        const on = busy.local || remoteOn;
        busyBar.hidden = !on;
        grid.classList.toggle('is-loading', busy.local);
        if (!on) return;
        busyBar.dataset.stage = remoteOn ? 'remote' : 'local';
        const detail = busy.local ? busy.detail : null;
        busyText.textContent = detail?.text || (remoteOn ? t('cat.remoteSearching') : t('cat.searching'));
        busyHint.textContent = detail ? detail.hint
            : remoteOn && !busy.local && grid.children.length > 0 ? t('cat.remoteHint') : '';
    }
    // Service stopped: the catalogue is read directly from the disk.
    const offlineBar = el('div', { class: 'cat-offline', role: 'status', hidden: true },
        icon('alert', 'icon--sm'), el('span', { text: t('cat.offlineBanner') }));
    busyBar.after(offlineBar);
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

    // Open a listing from another view (a download, for example).
    document.addEventListener('fiche:open', (event) => {
        location.hash = 'catalogue';
        openListing(dialog, event.detail);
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
            // "Watch later": only the kept listings (none → nothing).
            ...(state.later ? { ids: laterIds().length ? laterIds() : ['-'] } : {}),
            offset: state.offset,
            limit: PAGE,
        };
    }

    // "Load more": animated panel with the current step (see catalogue-more.js).
    const progress = moreProgress({
        more, grid, page: PAGE,
        onCancel: () => {
            // The response that will arrive will be ignored; the button comes back.
            state.request += 1;
            state.offset = Math.max(0, state.offset - PAGE);
            more.hidden = false;
        },
    });

    /**
     * Grid search: we wait for the service instead of switching
     * right away to reading the disk (whose numbers would be
     * computed differently). During the wait, the banner says what it is doing:
     * search step, catalogue cleanup, restart. Reading the
     * disk is only used if the service does not come back.
     */
    async function searchWaiting(q, ticket) {
        const suivi = randomId();
        const started = Date.now();
        const wait = { reason: '', step: 0, menage: null, busyTries: 0 };
        const describe = () => {
            const text = wait.reason === 'restart' ? t('cat.waitRestart')
                : wait.reason === 'busy' ? t('cat.waitBusy')
                    : stepNow(Math.min(wait.step, 3), PAGE);
            const hints = [];
            if (wait.menage) {
                const pct = Math.floor((wait.menage.fait * 100) / Math.max(1, wait.menage.total));
                hints.push(t('cat.waitTidy', { n: pct }));
            }
            const elapsed = Date.now() - started;
            if (elapsed > SHOW_SECONDS_AFTER) hints.push(t('cat.moreSeconds', { n: Math.floor(elapsed / 1000) }));
            busy.detail = { text, hint: hints.join(' · ') };
            if (busy.local) showBusy();
        };
        let polling = true;
        (async () => {
            while (polling && ticket === state.request) {
                await new Promise((resolve) => { setTimeout(resolve, STEP_POLL_MS); });
                if (!polling || ticket !== state.request) break;
                try {
                    const a = await api.catalogueStepOnce(suivi);
                    if (Number.isInteger(a?.etape)) wait.step = a.etape;
                    wait.menage = a?.menage ?? null;
                } catch {
                    /* service stopped or busy: the reason is already displayed */
                }
                if (polling) describe();
            }
        })();
        try {
            for (;;) {
                if (ticket !== state.request) throw STALE;
                try {
                    const result = await api.catalogueSearchOnce({ ...q, attendre: true, suivi });
                    return result;
                } catch (err) {
                    if (err === SERVICE_DOWN) {
                        wait.reason = 'restart';
                        if (Date.now() - started > RESTART_WAIT_MS) break;
                    } else if (err === SERVICE_BUSY) {
                        wait.reason = 'busy';
                        wait.busyTries += 1;
                        if (wait.busyTries >= BUSY_TRIES) break;
                    } else throw err;
                    describe();
                    await new Promise((resolve) => { setTimeout(resolve, RETRY_MS); });
                }
            }
            if (ticket !== state.request) throw STALE;
            // The service does not come back: direct disk read.
            return await api.catalogueSearchOnce({ ...q, secours: true });
        } finally {
            polling = false;
            if (ticket === state.request) busy.detail = null;
        }
    }

    async function load(append = false) {
        state.offset = append ? state.offset + PAGE : 0;
        const ticket = ++state.request;
        const suivi = append ? progress.begin() : (progress.end(), null);
        // Beyond a moment without a response, the "Searching…" banner is displayed.
        const slow = append ? 0 : setTimeout(() => {
            if (ticket !== state.request) return;
            busy.local = true;
            showBusy();
        }, LOCAL_BUSY_AFTER);
        try {
            const result = append
                ? await api.catalogueSearch({ ...query(), suivi })
                : await searchWaiting(query(), ticket);
            if (ticket !== state.request) return; // a more recent search took over
            clearTimeout(slow);
            busy.local = false;
            renderChips(chips, result.counts, state.category, state.later);
            renderGenres(genres, result.genres ?? [], state.genre, result.total);
            lastCounts = JSON.stringify([result.counts, result.genres, result.total]);
            if (!append) state.memo = { recent: [], waiting: [] };
            const last = state.offset + result.items.length >= result.total;
            const items = spread(result.items, state.memo, last);
            state.items = append ? [...state.items, ...items] : items;
            const cards = items.map(makeCard);
            if (append) {
                progress.clearSkeletons();
                grid.append(...cards);
            } else grid.replaceChildren(...cards);
            if (state.mode === 'vitrine') drawShowcase();
            if (suivi) progress.images(cards).then(() => { if (ticket === state.request) more.hidden = last; });
            else more.hidden = last;
            showSummary(result);
            showSuggestion(result.suggestion);
            state.loaded = true;
            if (!append) askOthers(result);
            showEmpty(result.total);
            showBusy();
        } catch (err) {
            if (ticket === state.request) {
                clearTimeout(slow);
                busy.local = false;
                showBusy();
                if (suivi) {
                    progress.end();
                    state.offset = Math.max(0, state.offset - PAGE);
                    more.hidden = false;
                }
            }
            if (err !== STALE) toast(errorMessage(err), 'error');
        }
    }
    /**
     * A previous search was still occupying the other Veldra (we type
     * fast): the last question restarts as soon as there is room.
     */
    let retry = 0;
    function retryLater(key) {
        clearTimeout(retry);
        retry = setTimeout(() => {
            if (key === remoteKey() && lastResult) askOthers(lastResult);
        }, 3_000);
    }
    /** "No listing" only when the other Veldra have finished searching. */
    function showEmpty(total) {
        view.querySelector('[data-cat-empty]').hidden = total > 0 || busy.remote === remoteKey();
    }

    /**
     * Search on the other Veldra: when the search finds few
     * listings here, the question goes to about twenty connected Veldra.
     * The received listings enter the catalogue and the grid is reread.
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
        offlineBar.hidden = !result.offline;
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
        setRemote(key, '');
        busy.remote = key;
        showBusy();
        // The received listings enter the catalogue as responses arrive: the
        // grid is reread as soon as there are new ones, without waiting for the end.
        let seen = result.total;
        const watch = setInterval(async () => {
            if (key !== remoteKey() || state.offset > 0) return;
            try {
                const now = await api.catalogueSearchOnce({ ...query(), offset: 0, limit: 1, attendre: true });
                if (key === remoteKey() && now.total > seen) {
                    seen = now.total;
                    load();
                }
            } catch {
                /* service busy: we will look on the next tick */
            }
        }, REMOTE_REFRESH);
        const done = (text, pending = false) => {
            // Received listings are still entering: the grid keeps being
            // reread for a while, without a banner.
            if (pending) setTimeout(() => clearInterval(watch), REMOTE_TAIL);
            else clearInterval(watch);
            if (busy.remote === key) busy.remote = '';
            if (remote.key === key) setRemote(key, text);
            showBusy();
            if (lastResult && key === remoteKey()) showEmpty(lastResult.total);
        };
        try {
            const r = await api.catalogueRemoteSearch({ query: q, category: state.category });
            if (r.skipped) {
                // Too early or another search in progress: asked again on the next attempt.
                if (r.skipped !== 'deja-posee') asked.delete(key);
                done('');
                if (r.skipped === 'occupe' || r.skipped === 'trop-tot') retryLater(key);
                return;
            }
            const text = !r.asked ? t('cat.remoteNobody')
                : r.added > 0 ? t(r.added === 1 ? 'cat.remoteFoundOne' : 'cat.remoteFound', { n: r.added, peers: r.answered })
                    : t('cat.remoteNone', { peers: r.answered });
            done(text, r.pending);
            if (r.added > 0 && key === remoteKey()) load();
        } catch {
            asked.delete(key);
            done('');
        }
    }

    /**
     * Updates the figures (tabs, genres, total) without touching the
     * grid: nothing flickers, the display stays where it is. Only the
     * elements whose figure changed are redrawn.
     */
    let lastCounts = '';
    async function refreshCounts() {
        if (!state.loaded || view.hidden) return;
        const ticket = state.request;
        try {
            // Service only: the slow disk read is not for a background poll.
            const result = await api.catalogueSearchOnce({ ...query(), offset: 0, limit: 1, attendre: true });
            if (ticket !== state.request) return; // a search took place in the meantime
            const counts = JSON.stringify([result.counts, result.genres, result.total]);
            if (counts === lastCounts) return;
            lastCounts = counts;
            renderChips(chips, result.counts, state.category, state.later);
            renderGenres(genres, result.genres ?? [], state.genre, result.total);
            more.hidden = progress.active || state.offset + PAGE >= result.total;
            view.querySelector('[data-cat-empty]').hidden = result.total > 0 || grid.children.length > 0 || busy.remote === remoteKey();
            showSummary(result);
        } catch {
            /* service unavailable: retry on the next tick */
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
    // Reset keeps the X content setting, which is not a filter.
    filters.addEventListener('reset', () => {
        const keep = filters.elements.adult.value;
        setTimeout(() => {
            filters.elements.adult.value = keep;
            filters.dispatchEvent(new Event('input', { bubbles: true }));
        });
    });
    more.addEventListener('click', () => load(true));

    // "Did you mean…?": one click restarts the search on this title.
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
        const node = card(item, () => openListing(dialog, item.id), images);
        node.append(laterMark(item));
        return node;
    };
    const drawShowcase = () => renderShowcase(showcase, state.items, {
        byGenre: Boolean(state.category), makeCard, images, open: (item) => openListing(dialog, item.id),
    });
    bindViewModes(view.querySelector('[data-cat-modes]'), grid, (mode) => {
        state.mode = mode;
        grid.hidden = mode === 'vitrine';
        showcase.hidden = mode !== 'vitrine';
        if (mode === 'vitrine') drawShowcase();
        else showcase.replaceChildren();
    });

    let typing = 0;
    const onSearch = () => {
        clearTimeout(typing);
        const text = search.value.trim();
        // The "Search in progress…" banner is displayed as soon as typing starts.
        busy.local = true;
        showBusy();
        const pause = text.length > 0 && text.length < 3 ? SHORT_TYPING_PAUSE : TYPING_PAUSE;
        typing = setTimeout(() => {
            state.query = search.value.trim();
            if (location.hash !== '#catalogue') location.hash = 'catalogue';
            load();
        }, pause);
    };
    search.addEventListener('input', onSearch);

    // X content: same setting as in Settings, editable in place.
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
    // "View" of an alert: its words, in its category.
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
    // "All" first, "Watch later" last.
    container.replaceChildren(
        chip('', t('cat.all'), all),
        ...CATEGORIES.map((c) => chip(c, t(`category.${c}`), map.get(c) ?? 0)),
        el('button', { class: 'chip chip--later', type: 'button', 'aria-pressed': String(later), dataset: { later: '' } },
            icon('bookmark', 'icon--sm'), t('later.tab'), el('span', { class: 'chip__count', text: saved.toLocaleString(locale()) })),
    );
}

/** Subcategories of the chosen category, with their counters. */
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

async function openListing(dialog, id) {
    const body = dialog.querySelector('[data-listing-body]');
    try {
        const f = await api.catalogueListing(id);
        dialog.querySelector('.modal__title').textContent = t(`category.${f.category}`);
        body.replaceChildren(listingView(f));
        if (!dialog.open) dialog.showModal();
    } catch (err) {
        toast(errorMessage(err), 'error');
    }
}

/** Wait between two questions to the service during the retrieval. */
const TORRENT_FILE_POLL_MS = 1500;
const TORRENT_FILE_ERRORS = ['aucun_pair', 'prive', 'lien'];

/**
 * "Generate a .torrent": the service retrieves the metadata (local
 * file, engine, or DHT peers), then "Save as" opens.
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
 * "Hide everything from this sharer": on a listing received from another
 * user. Two clicks (the second confirms); Settings › Catalogue
 * lets you undo it.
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

/** Line under the title: year, duration, season, version, size. */
function metaLine(f) {
    const d = f.details ?? {};
    const bits = [f.year, d.duree, d.saison && t('listing.season', { n: d.saison }), d.episodes && t('listing.episodes', { n: d.episodes }),
        d.version && t('listing.version', { v: d.version }), d.artiste, d.auteur, f.size_bytes ? formatBytes(f.size_bytes) : null].filter(Boolean);
    return el('div', { class: 'fp-meta' }, bits.map((b) => el('span', { text: String(b) })));
}

const box = (title, ...body) => {
    const content = body.flat().filter(Boolean);
    if (!content.length) return null;
    return el('section', { class: 'fb-card' }, title && el('h4', { class: 'fb-card__title' }, title), ...content);
};

/**
 * "Dashboard" listing: everything visible at once, in three columns.
 * On the left the poster and the actions; in the center the presentation, the
 * details, the NFO and the room; on the right the health, the sharer and the
 * reviews.
 */
function listingView(f) {
    const rows = [];
    const row = (label, value) => {
        if (value === null || value === undefined || value === '') return;
        rows.push(el('dt', { text: label }), el('dd', { text: String(value) }));
    };
    for (const key of f.detail_keys) row(t(`detail.${key}`), f.details?.[key]);
    row(t('cat.size'), f.size_bytes ? formatBytes(f.size_bytes) : null);
    row(t('cat.licence'), f.licence);
    row(t('cat.published'), f.published_at ? formatDate(f.published_at) : null);

    const download = downloadButton(f);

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
        class: 'btn btn--ghost btn--block listing__work', type: 'button',
        onclick: () => document.dispatchEvent(new CustomEvent('catalogue:work', {
            detail: { work: f.work ?? null, title: f.year ? `${f.title} (${f.year})` : f.title },
        })),
    }, icon('grid', 'icon--sm'), t(f.category === 'serie' ? 'cat.workSerie' : 'cat.workFilm'));

    const extras = listingExtras(f);
    const owned = extras.pop();
    const actions = el('div', { class: 'fb-actions' },
        trailer, torrentFileButton(f), exeCheck.button, allOfWork, ...extras);
    actions.querySelectorAll('.btn').forEach((b) => b.classList.add('btn--sm'));

    const head = el('header', { class: 'fb-head' },
        el('div', { class: 'fb-head__text' },
            el('h3', { class: 'listing__title fb-title', text: f.title }),
            metaLine(f)),
        el('div', { class: 'fb-head__tags' }, variantTags(f), healthPill(f)));

    const left = el('div', { class: 'fb-col fb-col--left' },
        poster(f.category, f.title, f.image_hex), download, laterButton(f), actions, owned,
        !f.magnet && el('p', { class: 'field__help', text: t('cat.noLink') }));

    const center = el('div', { class: 'fb-col fb-col--center' },
        listingCopies(f),
        exeCheck.result,
        box(null, f.description && el('p', { class: 'listing__desc', text: f.description }), genreTags(f),
            f.tags?.length > 0 && el('div', { class: 'listing__tags' }, f.tags.map((tag) => el('span', { class: 'badge badge--muted', text: tag })))),
        box(t('listing.details'), rows.length > 0 && el('dl', { class: 'kv' }, rows)),
        box([icon('info', 'icon--sm'), t('listing.nfo')], nfoBlock(f)),
        listingChat(f));

    const right = el('div', { class: 'fb-col fb-col--right' },
        box(null, healthWithRecheck(f)),
        box(t('listing.publisher'), publisherBlock(f, el('div', { class: 'channel-follow__group' }, followButton(f), maskButton(f)))),
        box(t('listing.reviews'), listingReviews(f, { titled: false })));

    return el('div', { class: 'fiche listing-b' }, head, el('div', { class: 'fb-cols' }, left, center, right));
}

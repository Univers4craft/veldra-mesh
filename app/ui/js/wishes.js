/**
 * Catalogue › Demandes : les films et séries que les utilisateurs aimeraient
 * trouver. On en demande un en le cherchant sur TMDB (avec sa propre clé) ;
 * la demande, signée, passe d'un Veldra à l'autre. « Moi aussi » s'ajoute à
 * une demande, « Je l'ai » propose de choisir l'un de ses partages (les plus
 * ressemblants d'abord), qui est alors relié à l'œuvre, ou d'en ajouter un
 * nouveau, déjà rempli. Dès que
 * l'œuvre arrive au catalogue, la demande passe en « Disponible » et le
 * demandeur reçoit une notification sur l'accueil.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { bindDialog, debounce, el, errorMessage, icon, setLoading, toast } from './ui.js';
import { hexCover, openListing } from './desktop/covers.js';

const REFRESH_MS = 60_000;

export function initWishes() {
    const view = document.querySelector('[data-view="demandes"]');
    const list = view.querySelector('[data-wish-list]');
    const tabs = view.querySelector('[data-wish-tabs]');
    const dialog = document.getElementById('wish-dialog');
    const search = dialog.querySelector('[data-wish-search]');
    const found = dialog.querySelector('[data-wish-found]');
    bindDialog(dialog);
    const haveDialog = document.getElementById('wish-have-dialog');
    const haveList = haveDialog.querySelector('[data-wish-have-list]');
    const haveFilter = haveDialog.querySelector('[data-wish-have-filter]');
    const haveNew = haveDialog.querySelector('[data-wish-have-new]');
    const haveError = haveDialog.querySelector('[data-wish-have-error]');
    bindDialog(haveDialog);
    let entries = [];
    let tab = 'toutes';
    let timer = null;

    const category = (kind) => (kind === 'tv' ? 'serie' : 'film');
    const label = (e) => (e.year ? `${e.title} (${e.year})` : e.title);

    async function pseudo() {
        const state = await api.authState().catch(() => ({}));
        return state.session?.pseudo ?? '';
    }

    async function ask(kind, tmdb) {
        try {
            entries = await api.wishAdd(kind, tmdb, await pseudo());
            render();
            toast(t('wish.sent'));
            return true;
        } catch (err) {
            toast(errorMessage(err), 'error');
            return false;
        }
    }

    /** Ajout d'un nouveau partage, déjà rempli et relié à l'œuvre. */
    function addNew(e) {
        location.hash = 'partages';
        document.dispatchEvent(new CustomEvent('share:prefill', {
            detail: { category: category(e.kind), title: label(e), tmdb: e.work },
        }));
    }

    /** « Je l'ai » : choisir l'un de ses partages, ou en ajouter un. */
    async function have(e) {
        let settings;
        let states = [];
        try {
            [settings, states] = await Promise.all([api.settings(), api.shares().catch(() => [])]);
        } catch (err) {
            toast(errorMessage(err), 'error');
            return;
        }
        const choices = shareChoices(settings.shares ?? [], states);
        if (!choices.length) {
            addNew(e);
            return;
        }
        const ranked = rankShares(choices, e);
        haveDialog.querySelector('[data-wish-have-help]').textContent = t('wish.haveHelp', { title: label(e) });
        haveError.hidden = true;
        haveFilter.value = '';
        haveNew.onclick = () => {
            haveDialog.close();
            addNew(e);
        };
        const draw = () => {
            const q = words(haveFilter.value);
            const shown = ranked.filter((r) => q.every((w) => r.words.includes(w) || r.words.some((x) => x.startsWith(w))));
            haveList.replaceChildren(...(shown.length ? shown.map((r) => shareChoice(r, e, states)) : [el('li', { class: 'field__help', text: t('wish.haveNone') })]));
        };
        haveFilter.oninput = draw;
        draw();
        haveDialog.showModal();
        haveFilter.focus();
    }

    function shareChoice(r, e, states) {
        const { share } = r;
        const linked = share.tmdb === e.work;
        const state = states.find((s) => s.path === share.path);
        const meta = [
            t(`category.${share.category}`),
            share.library && t('wish.haveInLibrary', { name: folderName(share.library) }),
            state && t(`shares.status.${state.status}`),
        ].filter(Boolean).join(' · ');
        const pick = el('button', {
            class: 'btn btn--primary btn--sm', type: 'button', text: t('wish.havePick'), disabled: linked,
            onclick: (event) => {
                event.stopPropagation();
                link(share, e, pick);
            },
        });
        // Toute la ligne se choisit, pas seulement le bouton.
        return el('li', {
            class: `wish-found__item wish-have__item${r.close ? ' wish-found__item--close' : ''}`,
            onclick: () => { if (!pick.disabled) pick.click(); },
        },
            icon('folder', 'wish-have__icon'),
            el('div', { class: 'wish-found__text' },
                el('strong', { text: r.name }),
                el('span', { class: 'wish__meta', text: meta }),
                el('span', { class: 'wish-have__path', text: share.path, title: share.path }),
                (linked || r.close) && el('span', { class: `badge${linked ? ' badge--success' : ''}`, text: t(linked ? 'wish.haveLinked' : 'wish.haveClose') })),
            pick);
    }

    /**
     * Relie le partage à l'œuvre demandée ; sa fiche est republiée. Un
     * élément de bibliothèque devient un partage à part (la bibliothèque ne
     * peut pas porter d'œuvre) : il garde son torrent et prend l'œuvre.
     */
    async function link(share, e, button) {
        if (haveDialog.hasAttribute('data-busy')) return;
        haveDialog.toggleAttribute('data-busy', true);
        haveError.hidden = true;
        setLoading(button, true);
        try {
            // Réglages relus juste avant : rien d'autre n'est écrasé.
            const current = await api.settings();
            const list = current.shares ?? [];
            const tmdb = e.work;
            const cat = category(e.kind);
            const shares = list.some((s) => s.path === share.path && !s.library)
                ? list.map((s) => (s.path === share.path ? { ...s, tmdb, category: cat } : s))
                : [...list, { path: share.path, category: cat, title: '', description: '', pseudo: share.pseudo ?? '', library: false, tmdb }];
            const saved = await api.saveSettings({ ...current, shares });
            if (!saved?.shares?.some((s) => s.path === share.path && s.tmdb === tmdb)) {
                throw t('wish.haveRefused');
            }
            haveDialog.close();
            toast(t('wish.haveDone', { title: label(e) }));
            document.dispatchEvent(new Event('shares:changed'));
            document.dispatchEvent(new Event('catalogue:changed'));
            setTimeout(refresh, 3000);
        } catch (err) {
            // Affichée dans la fenêtre : une notification passerait dessous.
            haveError.textContent = errorMessage(err);
            haveError.hidden = false;
        } finally {
            setLoading(button, false);
            haveDialog.removeAttribute('data-busy');
        }
    }

    function card(e) {
        const count = e.by.length;
        return el('article', { class: `wish${e.available ? ' wish--available' : ''}` },
            hexCover(e.poster_hex, category(e.kind), e.title, 'wish__cover'),
            el('div', { class: 'wish__body' },
                el('strong', { class: 'wish__title', text: label(e) }),
                el('span', { class: 'wish__meta', text: [t(`category.${category(e.kind)}`), t(count > 1 ? 'wish.countMany' : 'wish.countOne', { n: count })].join(' · ') }),
                el('span', { class: 'wish__by', text: e.by.slice(0, 4).join(', ') + (count > 4 ? '…' : '') }),
                el('div', { class: 'wish__actions' },
                    e.available
                        ? el('button', { class: 'btn btn--primary btn--sm', type: 'button', onclick: () => openListing(e.available) },
                            icon('download', 'icon--sm'), t('wish.open'))
                        : [
                            !e.mine && el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('wish.metoo'), onclick: () => ask(e.kind, e.tmdb) }),
                            el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('wish.have'), onclick: () => have(e) }),
                        ],
                    e.mine && el('button', {
                        class: 'icon-btn', type: 'button', title: t('wish.withdraw'), 'aria-label': t('wish.withdraw'),
                        onclick: async () => {
                            try {
                                await api.wishWithdraw(e.work);
                                await refresh();
                            } catch (err) {
                                toast(errorMessage(err), 'error');
                            }
                        },
                    }, icon('trash', 'icon--sm')))),
            e.available && el('span', { class: 'badge badge--success wish__ribbon', text: t('wish.available') }),
            e.mine && !e.available && el('span', { class: 'badge wish__ribbon', text: t('wish.mine') }));
    }

    function render() {
        const shown = entries.filter((e) => (tab === 'miennes' ? e.mine : tab === 'disponibles' ? e.available : true));
        list.replaceChildren(...shown.map(card));
        // Onglet « Alertes » : son panneau prend la place de la grille.
        const alerts = tab === 'alertes';
        list.hidden = alerts;
        view.querySelector('[data-alerts]').hidden = !alerts;
        if (alerts) document.dispatchEvent(new CustomEvent('alerts:show'));
        view.querySelector('[data-wish-empty]').hidden = alerts || shown.length > 0;
        const ready = entries.filter((e) => e.mine && e.available).length;
        const badge = document.querySelector('[data-wish-badge]');
        badge.textContent = String(ready);
        badge.hidden = ready === 0;
    }

    async function refresh() {
        clearTimeout(timer);
        try {
            entries = await api.wishes();
            render();
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
        if (!view.hidden) timer = setTimeout(refresh, REFRESH_MS);
    }

    tabs.addEventListener('click', (event) => {
        const chip = event.target.closest('[data-tab]');
        if (!chip) return;
        tab = chip.dataset.tab;
        tabs.querySelectorAll('[data-tab]').forEach((c) => c.setAttribute('aria-pressed', String(c === chip)));
        render();
    });

    view.querySelector('[data-wish-new]').addEventListener('click', () => {
        search.value = '';
        found.replaceChildren();
        dialog.showModal();
        search.focus();
    });

    search.addEventListener('input', debounce(async () => {
        const q = search.value.trim();
        if (q.length < 2) {
            found.replaceChildren();
            return;
        }
        try {
            const results = await api.wishesSearch(q);
            if (search.value.trim() !== q) return;
            found.replaceChildren(...(results.length ? results.map((r) => el('li', { class: 'wish-found__item' },
                hexCover(r.poster_hex, category(r.kind), r.title, 'wish-found__cover'),
                el('div', { class: 'wish-found__text' },
                    el('strong', { text: label(r) }),
                    el('span', { class: 'wish__meta', text: t(`category.${category(r.kind)}`) }),
                    r.overview && el('p', { class: 'wish-found__overview', text: r.overview })),
                el('button', {
                    class: 'btn btn--primary btn--sm', type: 'button', text: t('wish.ask'),
                    onclick: async () => { if (await ask(r.kind, r.tmdb)) dialog.close(); },
                }))) : [el('li', { class: 'field__help', text: t('wish.noResult') })]));
        } catch (err) {
            found.replaceChildren(el('li', { class: 'field__error', text: errorMessage(err) }));
        }
    }, 400));

    document.addEventListener('view:show', (event) => {
        if (event.detail === 'demandes') refresh();
        else clearTimeout(timer);
    });
    // Le badge du menu se met à jour même sans ouvrir la page.
    api.wishes().then((list) => { entries = list; render(); }).catch(() => { /* service pas encore prêt */ });
}

/** Mots d'un titre ou d'un nom de dossier, sans accents ni ponctuation. */
export function words(text) {
    return String(text ?? '')
        .normalize('NFD').replace(/[\u0300-\u036f]/g, '')
        .toLowerCase()
        .split(/[^a-z0-9]+/)
        .filter((w) => w.length > 1 || /\d/.test(w));
}

const folderName = (path) => path.split(/[\\/]/).filter(Boolean).pop() || path;

/**
 * Ce qu'on peut relier à une demande : les partages simples, et pour une
 * bibliothèque ses éléments (sous-dossiers ou fichiers), car c'est l'un
 * d'eux qui contient l'œuvre. `library` : dossier de la bibliothèque.
 */
export function shareChoices(shares, states) {
    const own = new Set(shares.filter((s) => !s.library).map((s) => s.path));
    const out = shares.filter((s) => !s.library);
    for (const lib of shares.filter((s) => s.library)) {
        for (const item of states) {
            if (item.library !== lib.path || own.has(item.path)) continue;
            own.add(item.path);
            out.push({ path: item.path, category: lib.category, title: '', pseudo: lib.pseudo ?? '', tmdb: '', library: lib.path });
        }
    }
    return out;
}

/**
 * Partages classés par ressemblance avec la demande : part des mots du titre
 * retrouvés dans le titre ou le dossier, plus l'année et la catégorie. Le
 * partage déjà relié à l'œuvre passe en tête.
 */
export function rankShares(shares, wish) {
    const wanted = words(wish.title);
    const cat = wish.kind === 'tv' ? 'serie' : 'film';
    const ranked = shares.map((share, i) => {
        const name = share.title || folderName(share.path);
        const own = words(`${share.title} ${folderName(share.path)}`);
        const hits = wanted.filter((w) => own.includes(w)).length;
        let score = wanted.length ? hits / wanted.length : 0;
        if (wish.year && own.includes(String(wish.year))) score += 0.2;
        if (share.category === cat) score += 0.1;
        if (share.tmdb === wish.work) score += 10;
        return { share, name, words: words(`${name} ${share.path}`), score, full: hits > 0 && hits === wanted.length, i };
    }).sort((a, b) => b.score - a.score || a.name.localeCompare(b.name) || a.i - b.i);
    // « Ressemble à la demande » : seulement les meilleurs, titre complet retrouvé.
    const best = ranked.find((r) => r.full)?.score;
    return ranked.map((r) => ({ ...r, close: r.full && r.score === best }));
}

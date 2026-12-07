/**
 * Ajouter un partage : choisir les œuvres d'un dossier (même rangées dans
 * des sous-dossiers « Films/ », « Séries/ »…), groupées par type, avec leur
 * chemin, et décider du .torrent de chacune : celui rangé à côté s'il
 * correspond, un autre choisi à la main, ou un torrent généré. Le service
 * analyse le dossier (`shares_analyse`) et retrouve l'œuvre de chaque
 * .torrent ajouté (`shares_associate`).
 */
import { api } from './api.js';
import { CATEGORIES } from './catalogue.js';
import { t } from './i18n.js';
import { el, errorMessage, formatBytes, icon, toast } from './ui.js';

/** Au-delà, les groupes s'ouvrent fermés. */
const OPEN_LIMIT = 80;

const baseName = (path) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;

export function sharePicker(dialog, { onChange }) {
    const box = dialog.querySelector('[data-share-picker]');
    const list = box.querySelector('[data-pick-list]');
    const search = box.querySelector('[data-pick-search]');
    const all = box.querySelector('[data-pick-all]');
    const summary = box.querySelector('[data-pick-summary]');
    const torrentsBox = dialog.querySelector('[data-share-pick-torrents]');
    const torrentList = torrentsBox.querySelector('[data-pick-torrents]');
    const torrentAlert = torrentsBox.querySelector('[data-pick-torrents-alert]');
    const foot = dialog.querySelector('[data-pick-foot]');

    let root = '';
    let items = [];
    /** Chemin → type choisi. */
    const category = new Map();
    const checked = new Set();
    /** Chemin → .torrent choisi à la main (réponse de shares_associate). */
    const chosen = new Map();
    /** Chemins qui utilisent leur .torrent voisin (sinon : généré). */
    const useNear = new Set();
    /** Éléments apparus depuis le dernier enregistrement. */
    const fresh = new Set();
    /** .torrent ajoutés sans œuvre retrouvée : { torrent, name, error }. */
    let loose = [];
    const open = new Map();
    let token = 0;

    const byPath = (path) => items.find((i) => i.path === path);

    /** Le .torrent utilisé pour l'œuvre `path`, ou null : il sera généré. */
    function torrentFor(path) {
        if (chosen.has(path)) return chosen.get(path).torrent;
        const nearby = byPath(path)?.torrent;
        return nearby && useNear.has(path) ? nearby.file : null;
    }

    search.addEventListener('input', () => renderList());
    all.addEventListener('change', () => {
        visible().forEach((i) => (all.checked ? checked.add(i.path) : checked.delete(i.path)));
        renderList();
    });
    torrentsBox.querySelector('[data-pick-add-torrents]').addEventListener('click', addTorrents);

    function visible() {
        const q = search.value.trim().toLowerCase();
        return q ? items.filter((i) => i.path.toLowerCase().includes(q)) : items;
    }

    /** Types corrigés à la main : l'analyse ne les change plus. */
    const userCat = new Set();
    const seen = new Set();
    let picks = [];
    /** L'analyse lit encore les fichiers. */
    let reading = false;

    /**
     * Analyse `dir`. `share` : le partage modifié (sa sélection), ou null.
     * Renvoie la première réponse (la liste arrive vite, les tailles et les
     * .torrent voisins ensuite : on redemande en fond), ou null si le
     * dossier est illisible.
     */
    async function load(dir, share) {
        const mine = ++token;
        root = dir;
        for (const set of [category, checked, chosen, useNear, open, userCat, seen, fresh]) set.clear();
        loose = [];
        items = [];
        search.value = '';
        picks = share?.items ?? [];
        const library = Boolean(share?.library);
        let analysis;
        try {
            analysis = await api.shareAnalyse(dir, true);
            // Un disque lent : la liste arrive après quelques secondes.
            while (!analysis.done && !analysis.items.length) {
                if (mine !== token) return null;
                analysis = await api.shareAnalyse(dir, false);
            }
        } catch (err) {
            toast(errorMessage(err), 'error');
            return null;
        }
        if (mine !== token) return null;
        apply(analysis, library);
        follow(mine, analysis, library);
        // Les .torrent enregistrés autres que le voisin : vérifiés à nouveau.
        const kept = picks.filter((p) => p.torrent);
        if (kept.length) {
            const again = await api.shareAssociate(dir, kept.map((p) => ({ file: p.torrent, item: p.name }))).catch(() => []);
            if (mine !== token) return null;
            again.filter((m) => m.item && !m.error).forEach((m) => chosen.set(m.item, m));
            render();
        }
        return analysis;
    }

    /** Redemande l'analyse jusqu'à ce qu'elle soit finie. */
    async function follow(mine, analysis, library) {
        let last = analysis;
        while (!last.done) {
            await new Promise((resolve) => { setTimeout(resolve, 1000); });
            if (mine !== token) return;
            try {
                last = await api.shareAnalyse(root, false);
            } catch {
                return;
            }
            if (mine !== token) return;
            apply(last, library);
        }
    }

    function apply(analysis, library) {
        const known = new Map(picks.map((p) => [p.name, p]));
        items = analysis.items;
        reading = !analysis.done;
        for (const item of items) {
            const pick = known.get(item.path);
            if (!seen.has(item.path)) {
                seen.add(item.path);
                // Nouveau partage, ou bibliothèque d'avant le choix : tout est coché.
                if (pick || !picks.length) checked.add(item.path);
                if (pick) userCat.add(item.path);
                if (library && picks.length && !pick) fresh.add(item.path);
            }
            if (!userCat.has(item.path)) category.set(item.path, item.category);
            else if (pick && !category.has(item.path)) category.set(item.path, pick.category);
            // Le .torrent voisin enregistré : de nouveau celui-là.
            if (pick?.torrent && pick.torrent === item.torrent?.file) {
                useNear.add(item.path);
                chosen.delete(item.path);
            }
        }
        const ms = (analysis.ms / 1000).toLocaleString(undefined, { maximumFractionDigits: 1 });
        summary.textContent = analysis.done
            ? t('shares.pickFound', {
                n: items.length, ms,
                types: groups().map(([cat, members]) => `${t(`category.${cat}`)} (${members.length})`).join(', '),
            })
            : t('shares.pickReading', { done: analysis.described, n: items.length });
        render();
    }

    const hasFolders = (analysis) => analysis.items.some((i) => i.dir || i.path.includes('/'));

    function groups() {
        const out = new Map();
        for (const item of visible()) {
            const cat = category.get(item.path);
            if (!out.has(cat)) out.set(cat, []);
            out.get(cat).push(item);
        }
        return CATEGORIES.filter((c) => out.has(c)).map((c) => [c, out.get(c)]);
    }

    function render() {
        renderList();
        renderTorrents();
    }

    function renderList() {
        const filtered = Boolean(search.value.trim());
        const many = items.length > OPEN_LIMIT;
        const nodes = groups().map(([cat, members]) => {
            const isOpen = filtered || (open.get(cat) ?? !many);
            const on = members.filter((i) => checked.has(i.path)).length;
            const head = el('input', {
                type: 'checkbox',
                'aria-label': t(`category.${cat}`),
                onchange: (e) => {
                    members.forEach((i) => (e.target.checked ? checked.add(i.path) : checked.delete(i.path)));
                    renderList();
                },
            });
            head.checked = on === members.length;
            head.indeterminate = on > 0 && on < members.length;
            const bytes = members.reduce((s, i) => s + i.bytes, 0);
            return el('li', { class: 'pick__group', dataset: { open: String(isOpen) } },
                el('div', { class: 'pick__head' },
                    head,
                    el('button', {
                        class: 'pick__toggle', type: 'button', 'aria-expanded': String(isOpen),
                        onclick: () => { open.set(cat, !isOpen); renderList(); },
                    },
                    icon('chevron', 'icon--sm icon--chevron'),
                    el('span', { class: 'pick__cat' }, icon(`cat-${cat}`, 'icon--sm')),
                    t(`category.${cat}`),
                    el('span', { class: 'pick__count', text: `${t('shares.pickChecked', { on, n: members.length })} · ${formatBytes(bytes)}` }))),
                isOpen && el('ul', { class: 'pick__items' }, members.map(row)));
        });
        list.replaceChildren(...(nodes.length ? nodes : [el('li', { class: 'pick__empty', text: t('shares.pickNone') })]));
        const shown = visible();
        const on = shown.filter((i) => checked.has(i.path)).length;
        all.checked = shown.length > 0 && on === shown.length;
        all.indeterminate = on > 0 && on < shown.length;
        renderFoot();
    }

    /** L'état du .torrent d'une œuvre, en une pastille. */
    function torrentBadge(item) {
        const manual = chosen.get(item.path);
        if (manual) {
            return el('span', { class: 'pick__state', dataset: { state: 'ok' } }, icon('check-circle', 'icon--xs'),
                t('shares.pickTorrentChosen', { found: manual.found, total: manual.total }));
        }
        const nearby = item.torrent;
        if (!nearby) return null;
        const state = nearby.state === 'ok' ? 'ok' : 'warn';
        const text = {
            ok: t('shares.pickNearOk'),
            partiel: t('shares.pickNearPartial', { found: nearby.found, total: nearby.total }),
            different: t('shares.pickNearDifferent'),
            'non-verifie': t('shares.pickNearSlow'),
        }[nearby.state];
        return el('span', { class: 'pick__state', dataset: { state }, title: nearby.file },
            icon(state === 'ok' ? 'check-circle' : 'alert', 'icon--xs'), text);
    }

    /**
     * Le .torrent d'une œuvre : généré (par défaut), celui qui existe déjà à
     * côté, ou un autre, cherché sur le disque.
     */
    function torrentSelect(item) {
        const manual = chosen.get(item.path);
        const nearby = item.torrent;
        const value = manual ? 'autre' : torrentFor(item.path) ? 'voisin' : 'generer';
        const options = [
            new Option(t('shares.pickGenerate'), 'generer', false, value === 'generer'),
            nearby && new Option(t('shares.pickUseExisting'), 'voisin', false, value === 'voisin'),
            manual && new Option(t('shares.pickUse', { name: baseName(manual.torrent) }), 'autre', false, value === 'autre'),
            new Option(t('shares.pickOther'), 'choisir'),
        ].filter(Boolean);
        return el('select', {
            class: 'input select pick__torrent', 'aria-label': t('shares.pickTorrentFor', { name: item.name }),
            title: manual?.torrent ?? (value === 'voisin' ? nearby.file : ''),
            dataset: { value },
            onchange: (e) => setTorrent(item, e.target.value),
        }, options);
    }

    async function setTorrent(item, value) {
        if (value === 'generer') {
            chosen.delete(item.path);
            useNear.delete(item.path);
        } else if (value === 'voisin') {
            chosen.delete(item.path);
            useNear.add(item.path);
        } else if (value === 'choisir') {
            await pickFor(item);
        }
        render();
    }

    /** Un .torrent choisi à la main pour cette œuvre, contrôlé. */
    async function pickFor(item) {
        try {
            const file = await api.pickTorrentFile();
            if (!file) return;
            const [m] = await api.shareAssociate(root, [{ file, item: item.path }]);
            if (!m || m.error) {
                toast(m?.error ?? t('shares.pickNotFound'), 'error');
                return;
            }
            chosen.set(item.path, m);
            checked.add(item.path);
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    }

    function row(item) {
        const on = checked.has(item.path);
        const box = el('input', {
            type: 'checkbox', 'aria-label': item.path,
            onchange: (e) => {
                if (e.target.checked) checked.add(item.path); else checked.delete(item.path);
                renderList();
            },
        });
        box.checked = on;
        const select = el('select', {
            class: 'input select pick__type', 'aria-label': t('cat.category'),
            onchange: (e) => { category.set(item.path, e.target.value); userCat.add(item.path); renderList(); },
        }, CATEGORIES.map((c) => new Option(t(`category.${c}`), c, false, c === category.get(item.path))));
        // Plus de fichiers que l'analyse n'en lit : la taille est un minimum.
        const more = item.partial ? '+' : '';
        const what = reading && item.files === 0 ? t('shares.pickReadingItem')
            : item.dir
                ? t(item.videos > 1 ? 'shares.pickFolderVideos' : 'shares.pickFolderFiles', {
                    n: `${item.videos > 1 ? item.videos : item.files}${more}`, size: `${formatBytes(item.bytes)}${more}`,
                })
                : t('shares.pickFile', { size: formatBytes(item.bytes) });
        const where = item.path.includes('/') ? item.path.slice(0, item.path.lastIndexOf('/') + 1) : '';
        return el('li', { class: 'pick__row', dataset: { checked: String(on) } },
            box,
            el('span', { class: 'pick__name' },
                el('span', { class: 'pick__title', title: item.name },
                    item.name,
                    fresh.has(item.path) && el('span', { class: 'badge badge--warning pick__new', text: t('shares.pickNew') })),
                el('span', { class: 'pick__path', title: `${root}/${item.path}` },
                    icon(item.dir ? 'folder' : 'cat-document', 'icon--xs'),
                    el('span', { class: 'pick__root', text: `${baseName(root)}/` }),
                    where && el('span', { class: 'pick__where', text: where }),
                    el('span', { text: item.name })),
                el('span', { class: 'pick__meta' }, el('span', { text: what }), torrentBadge(item))),
            select,
            torrentSelect(item));
    }

    async function addTorrents() {
        let files;
        try {
            files = await api.pickTorrentFiles();
        } catch (err) {
            toast(errorMessage(err), 'error');
            return;
        }
        const known = new Set([...chosen.values()].map((m) => m.torrent).concat(loose.map((m) => m.torrent)));
        files = (files ?? []).filter((f) => !known.has(f));
        if (!files.length) return;
        const found = await api.shareAssociate(root, files.map((file) => ({ file }))).catch((err) => {
            toast(errorMessage(err), 'error');
            return [];
        });
        for (const m of found) {
            if (m.item && !m.error) {
                // Un .torrent retrouvé coche son œuvre et devient le sien.
                chosen.set(m.item, m);
                checked.add(m.item);
            } else loose.push(m);
        }
        render();
    }

    async function attach(match, value) {
        if (!value) return;
        loose = loose.filter((m) => m !== match);
        if (value !== '-') {
            const [again] = await api.shareAssociate(root, [{ file: match.torrent, item: value }]).catch((err) => {
                toast(errorMessage(err), 'error');
                return [];
            });
            if (again && !again.error) {
                chosen.set(value, again);
                checked.add(value);
            } else loose.push(again ?? match);
        }
        render();
    }

    /** Les .torrent ajoutés : rattachés à leur œuvre, ou à rattacher. */
    function renderTorrents() {
        torrentAlert.hidden = loose.length === 0;
        torrentAlert.textContent = t('shares.pickTorrentsPending', { n: loose.length });
        const linked = [...chosen.values()].map((m) => {
            const how = m.how === 'nom' ? t('shares.pickByName')
                : m.how === 'fichiers' ? t('shares.pickByFiles', { found: m.found, total: m.total })
                    : t('shares.pickByHand');
            return el('li', { class: 'pick-torrent', dataset: { state: 'ok' } },
                el('span', { class: 'pick-torrent__icon' }, icon('check-circle')),
                el('span', { class: 'pick-torrent__body' },
                    el('span', { class: 'pick-torrent__name', title: m.torrent, text: baseName(m.torrent) }),
                    el('span', { class: 'pick-torrent__match' },
                        '→ ', el('strong', { text: m.item }), ' ',
                        el('span', { class: 'badge', text: how }),
                        m.found < m.total && el('span', {
                            class: 'badge badge--muted', text: t('shares.pickPartial', { found: m.found, total: m.total }),
                        }))),
                el('button', {
                    class: 'icon-btn', type: 'button', title: t('shares.torrentClear'), 'aria-label': t('shares.torrentClear'),
                    onclick: () => { chosen.delete(m.item); render(); },
                }, icon('close', 'icon--sm')));
        });
        const pending = loose.map((m) => el('li', { class: 'pick-torrent', dataset: { state: 'seul' } },
            el('span', { class: 'pick-torrent__icon' }, icon('alert')),
            el('span', { class: 'pick-torrent__body' },
                el('span', { class: 'pick-torrent__name', title: m.torrent, text: baseName(m.torrent) }),
                el('span', { class: 'pick-torrent__match', text: m.error ?? t('shares.pickNotFound') })),
            el('select', {
                class: 'input select pick-torrent__select', 'aria-label': t('shares.pickChoose'),
                onchange: (e) => attach(m, e.target.value),
            },
            new Option(t('shares.pickChoose'), ''),
            items.map((i) => new Option(i.path, i.path)),
            new Option(t('shares.torrentClear'), '-'))));
        torrentList.replaceChildren(...linked, ...pending);
        renderFoot();
    }

    function renderFoot() {
        const picked = items.filter((i) => checked.has(i.path));
        const bytes = picked.reduce((s, i) => s + i.bytes, 0);
        const linked = picked.filter((i) => torrentFor(i.path)).length;
        const parts = [t('shares.pickSelected', { n: picked.length }), formatBytes(bytes)];
        parts.push(t('shares.pickLinked', { n: linked }));
        if (picked.length - linked) parts.push(t('shares.pickGenerated', { n: picked.length - linked }));
        if (loose.length) parts.push(t('shares.pickPending', { n: loose.length }));
        foot.replaceChildren(el('strong', { text: parts[0] }), ` · ${parts.slice(1).join(' · ')}`);
        onChange?.(picked.length);
    }

    return {
        load,
        hasFolders,
        /** Montre ou cache la liste (mode « choisir les éléments »). */
        show(on) {
            box.hidden = !on;
            torrentsBox.hidden = !on;
            foot.hidden = !on;
            if (on) renderFoot();
        },
        reset() {
            token += 1;
            items = [];
            loose = [];
            chosen.clear();
            checked.clear();
            list.replaceChildren();
            this.show(false);
        },
        count: () => items.filter((i) => checked.has(i.path)).length,
        pending: () => loose.length,
        /** Les œuvres choisies, à enregistrer dans le partage. */
        picks: () => items.filter((i) => checked.has(i.path)).map((i) => ({
            name: i.path,
            category: category.get(i.path),
            torrent: torrentFor(i.path),
        })),
    };
}

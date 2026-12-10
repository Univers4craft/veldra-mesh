/**
 * Mes partages : ajouter, modifier et retirer les dossiers partagés. La liste
 * vit dans les réglages ; le service crée le torrent de chaque dossier, le
 * partage et publie sa fiche (signée, avec le pseudo de l'utilisateur).
 */
import { api } from './api.js';
import { openTrackersDialog } from './trackers-panel.js';
import { fillCategories } from './catalogue.js';
import { t } from './i18n.js';
import { initSeedbox } from './seedbox.js';
import { shareItem, sharesBrowser } from './shares-browser.js';
import { sharePicker } from './shares-pick.js';
import { nfoOf, openShareInfo, techSummary } from './share-info.js';
import { bindDialog, el, errorMessage, formatBytes, icon, toast } from './ui.js';

const REFRESH_MS = 3000;

export function initShares() {
    const view = document.querySelector('[data-view="partages"]');
    const dialog = document.getElementById('share-dialog');
    const form = dialog.querySelector('[data-form="share"]');
    const deleteDialog = document.getElementById('share-delete-dialog');
    const deleteButton = dialog.querySelector('[data-share-delete]');
    bindDialog(dialog);
    fillCategories(form.elements.category);

    let settings = null;
    let states = [];
    let editing = null;
    /** Œuvre TMDB d'un partage ajouté depuis une demande (« movie:603 »). */
    let prefillWork = '';
    let timer = null;
    const browser = sharesBrowser(view, { onChange: () => render(), open: openItem });
    const submit = form.querySelector('[type="submit"]');
    const modeBox = dialog.querySelector('[data-share-mode]');
    const scanning = dialog.querySelector('[data-share-scanning]');
    const picker = sharePicker(dialog, { onChange: () => labelSubmit() });
    const seedbox = initSeedbox(view);

    view.querySelector('[data-shares-tabs]').addEventListener('click', (event) => {
        const tab = event.target.closest('[data-shares-tab]');
        if (tab) showTab(tab.dataset.sharesTab);
    });
    function showTab(name) {
        view.querySelectorAll('[data-shares-tab]').forEach((b) => {
            const on = b.dataset.sharesTab === name;
            b.setAttribute('aria-selected', String(on));
            b.setAttribute('aria-pressed', String(on));
        });
        view.querySelectorAll('[data-shares-pane]').forEach((p) => { p.hidden = p.dataset.sharesPane !== name; });
        seedbox.setVisible(name === 'seedbox' && !view.hidden);
    }
    const currentTab = () => view.querySelector('[data-shares-tab][aria-selected="true"]')?.dataset.sharesTab ?? 'pc';

    /**
     * Vitrine : ouvre la fiche publiée, ou le partage s'il n'en a pas encore.
     * Un partage en erreur s'ouvre toujours, pour pouvoir le supprimer.
     */
    async function openItem(item) {
        if (item.hash && item.status !== 'erreur') {
            try {
                const { id } = await api.catalogueTorrent(item.hash);
                document.dispatchEvent(new CustomEvent('fiche:open', { detail: id }));
                return;
            } catch { /* pas encore de fiche : on ouvre le partage */ }
        }
        openDialog(item.share);
    }

    view.querySelectorAll('[data-share-add]').forEach((b) => b.addEventListener('click', () => openDialog(null)));
    dialog.querySelector('[data-share-pick]').addEventListener('click', async () => {
        try {
            const dir = await api.pickFolder();
            if (!dir) return;
            form.elements.path.value = dir;
            form.elements.torrent.value = '';
            await analyse(dir);
            if (form.elements.path.value === dir && !isLibrary()) await suggestTorrent(dir);
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    });
    dialog.querySelector('[data-share-torrent]').addEventListener('click', async () => {
        try {
            const file = await api.pickTorrentFile();
            if (!file) return;
            // Un torrent privé appartient à son tracker : il n'est pas partagé.
            const { private: isPrivate } = await api.shareTorrentPrivate(file);
            if (isPrivate) {
                toast(t('shares.torrentPrivate'), 'error');
                return;
            }
            form.elements.torrent.value = file;
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    });
    dialog.querySelector('[data-share-torrent-clear]').addEventListener('click', () => {
        form.elements.torrent.value = '';
    });

    const isLibrary = () => !modeBox.hidden && form.elements.mode.value === 'choix';

    /**
     * Montre les champs d'un partage simple, ou la liste des éléments à
     * choisir (un torrent par élément).
     */
    function showMode() {
        const library = isLibrary();
        dialog.querySelectorAll('[data-share-single]').forEach((node) => { node.hidden = library; });
        dialog.classList.toggle('modal--wide', library);
        picker.show(library);
        labelSubmit();
    }
    form.addEventListener('change', (event) => { if (event.target.name === 'mode') showMode(); });

    function labelSubmit() {
        const n = picker.count();
        submit.textContent = isLibrary() && !editing
            ? t(n === 1 ? 'shares.pickShareOne' : 'shares.pickShare', { n })
            : t('common.save');
    }

    /**
     * Analyse le dossier choisi : s'il a des sous-dossiers, on choisit
     * d'office ses éléments (un torrent chacun) ; « un seul torrent » reste
     * possible.
     */
    async function analyse(dir, share = null) {
        picker.reset();
        modeBox.hidden = true;
        scanning.hidden = false;
        showMode();
        const analysis = await picker.load(dir, share);
        if (form.elements.path.value !== dir) return;
        scanning.hidden = true;
        if (!analysis) return;
        modeBox.hidden = !share?.library && !picker.hasFolders(analysis);
        // Des sous-dossiers : on choisit les éléments, un torrent chacun.
        form.elements.mode.value = share?.library || (!share && picker.hasFolders(analysis)) ? 'choix' : 'un';
        showMode();
    }

    /** Propose le .torrent existant du dossier, s'il y en a un à côté. */
    async function suggestTorrent(dir) {
        const found = await api.shareTorrents(dir).catch(() => []);
        if (!found.length || form.elements.path.value !== dir) return;
        form.elements.torrent.value = found[0];
        toast(t('shares.torrentFound', { name: found[0].split(/[\\/]/).pop() }));
    }

    function openDialog(share) {
        editing = share;
        prefillWork = '';
        form.reset();
        const f = form.elements;
        f.path.value = share?.path ?? '';
        f.title.value = share?.title ?? '';
        f.description.value = share?.description ?? '';
        f.torrent.value = share?.torrent ?? '';
        picker.reset();
        modeBox.hidden = true;
        scanning.hidden = true;
        showMode();
        fillCategories(f.category, share?.category ?? 'film');
        dialog.querySelector('[data-share-pick]').hidden = Boolean(share);
        deleteButton.hidden = !share;
        dialog.querySelector('.modal__title').textContent = t(share ? 'shares.edit' : 'shares.add');
        dialog.showModal();
        // Une bibliothèque se modifie dans sa liste d'éléments.
        if (share?.library) analyse(share.path, share);
    }

    deleteButton.addEventListener('click', () => {
        if (editing) confirmDelete(editing);
    });

    /**
     * Supprime un partage après confirmation : le service arrête de le
     * partager et retire sa fiche, sans toucher aux fichiers du disque.
     */
    function confirmDelete(share) {
        const name = share.title || share.path.split(/[\\/]/).filter(Boolean).pop() || share.path;
        deleteDialog.querySelector('[data-share-delete-name]').textContent = `${name} — ${share.path}`;
        deleteDialog.returnValue = '';
        deleteDialog.showModal();
        deleteDialog.addEventListener('close', async () => {
            if (deleteDialog.returnValue !== 'confirm') return;
            if (await saveShares(settings.shares.filter((s) => s.path !== share.path))) {
                if (dialog.open) dialog.close();
                toast(t('shares.deleted'));
            }
        }, { once: true });
    }

    form.addEventListener('submit', async (event) => {
        event.preventDefault();
        const f = form.elements;
        if (!f.path.value) {
            toast(t('shares.pickFirst'), 'error');
            return;
        }
        const library = isLibrary();
        if (library && !picker.count()) {
            toast(t('shares.pickNothing'), 'error');
            return;
        }
        if (library && picker.pending()) {
            toast(t('shares.pickTorrentsLeft', { n: picker.pending() }), 'error');
            return;
        }
        const state = await api.authState().catch(() => ({}));
        const share = {
            path: f.path.value,
            category: f.category.value,
            title: library ? '' : f.title.value.trim(),
            description: library ? '' : f.description.value.trim(),
            torrent: library ? null : (f.torrent.value || null),
            pseudo: state.session?.pseudo ?? '',
            library,
            tmdb: editing?.tmdb ?? prefillWork,
            items: library ? picker.picks() : [],
        };
        const others = settings.shares.filter((s) => s.path !== (editing?.path ?? share.path));
        if (!editing && others.length !== settings.shares.length) {
            toast(t('shares.already'), 'error');
            return;
        }
        if (await saveShares([...others, share])) {
            dialog.close();
            toast(t(editing ? 'shares.updated' : 'shares.added'));
        }
    });

    async function saveShares(shares) {
        try {
            settings = await api.saveSettings({ ...settings, shares });
            await refresh();
            document.dispatchEvent(new Event('catalogue:changed'));
            return true;
        } catch (err) {
            toast(errorMessage(err), 'error');
            return false;
        }
    }

    async function refresh() {
        clearTimeout(timer);
        try {
            [settings, states] = await Promise.all([api.settings(), api.shares()]);
        } catch (err) {
            toast(errorMessage(err), 'error');
            return;
        }
        render();
        if (!view.hidden && states.some((s) => s.status === 'preparation')) {
            timer = setTimeout(refresh, REFRESH_MS);
        }
    }

    function render() {
        const shares = settings?.shares ?? [];
        const items = shares.map((share, i) => shareItem(share, states.find((st) => st.path === share.path), i));
        browser.render(items, (item) => row(item.share, item.state));
        view.querySelector('[data-shares-empty]').hidden = shares.length > 0;
        // Les éléments d'une bibliothèque sont déjà comptés dans son total.
        const total = states.filter((s) => !s.library).reduce((sum, s) => sum + (s.total_bytes || 0), 0);
        view.querySelector('[data-shares-summary]').textContent = shares.length
            ? t(shares.length === 1 ? 'shares.summaryOne' : 'shares.summary', { n: shares.length, size: formatBytes(total) })
            : '';
    }

    function row(share, state) {
        const name = share.title || share.path.split(/[\\/]/).filter(Boolean).pop() || share.path;
        const status = state?.status ?? 'preparation';
        const label = status === 'preparation' && share.torrent ? 'shares.status.verification' : `shares.status.${status}`;
        const parts = [t(`category.${share.category}`), t(label)];
        const items = share.library ? state?.items : null;
        const preparing = status === 'preparation' && (items ? items.total > 0 : state?.total_bytes > 0);
        const pct = !preparing ? 0 : items
            ? Math.floor(((items.shared + items.errors) / items.total) * 100)
            : Math.floor((state.done_bytes / state.total_bytes) * 100);
        if (share.library) {
            parts.splice(1, 0, t('shares.library'));
            if (items) {
                parts.push(t('shares.libraryItems', { shared: items.shared, total: items.total }));
                if (items.preparing) parts.push(t('shares.libraryPreparing', { n: items.preparing }));
                if (items.errors) parts.push(t('shares.libraryErrors', { n: items.errors }));
            }
            if (state?.total_bytes) parts.push(formatBytes(state.total_bytes));
        } else if (preparing) {
            parts.push(t(share.torrent ? 'shares.checked' : 'shares.progress', {
                pct, done: formatBytes(state.done_bytes), total: formatBytes(state.total_bytes),
            }));
        } else if (state?.total_bytes) parts.push(formatBytes(state.total_bytes));
        const button = (iconName, label, onclick) => el('button', {
            class: 'icon-btn', type: 'button', title: label, 'aria-label': label, onclick,
        }, icon(iconName, 'icon--sm'));
        const tech = share.library ? '' : techSummary(state);
        const hasNfo = !share.library && Boolean(nfoOf(state?.media));
        return el('li', { class: 'card share', dataset: { status } },
            icon('folder', 'share__icon'),
            el('span', { class: 'share__title' }, name, hasNfo && el('span', { class: 'share__nfo', text: t('listing.nfo') })),
            el('span', { class: 'share__meta', text: `${parts.join(' · ')} — ${share.path}` }),
            tech && el('span', { class: 'share__meta share__tech', text: tech }),
            preparing && el('progress', {
                class: 'progress share__progress', max: '100', value: String(pct), 'aria-label': t('shares.status.preparation'),
            }),
            state?.wanted && el('span', { class: 'share__meta share__wanted', text: t('shares.wanted') }),
            state?.error && el('span', {
                class: 'share__meta field__error',
                text: state.error_code === 'prive' ? t('shares.torrentPrivate') : state.error,
            }),
            el('span', { class: 'share__actions' },
                !share.library && button('info', t('shares.info'), () => openShareInfo(share, state, name)),
                button('folder', t('shares.open'), () => api.openFolder(share.path).catch((err) => toast(errorMessage(err), 'error'))),
                button('edit', t('shares.edit'), () => openDialog(share)),
                status === 'partage' && state?.info_hash
                    && button('network', t('trk.title'), () => openTrackersDialog(state.info_hash, name)),
                button('trash', t('shares.remove'), () => confirmDelete(share))));
    }

    // « Je l'ai » sur une demande : l'ajout d'un nouveau partage, déjà rempli.
    document.addEventListener('share:prefill', async (event) => {
        if (!settings) await refresh();
        openDialog(null);
        fillCategories(form.elements.category, event.detail.category);
        form.elements.title.value = event.detail.title ?? '';
        prefillWork = event.detail.tmdb ?? '';
    });

    // Un partage relié à une demande depuis Catalogue › Demandes.
    document.addEventListener('shares:changed', () => { if (settings) refresh(); });

    document.addEventListener('view:show', (event) => {
        if (event.detail === 'partages') {
            refresh();
            showTab(currentTab());
        } else {
            clearTimeout(timer);
            seedbox.setVisible(false);
        }
    });
}

/**
 * Trackers d'un torrent (téléchargement ou partage) : ceux du torrent, ceux
 * ajoutés à la main, l'ajout et le retrait, et « Vérifier » qui demande à
 * chaque tracker combien de partageurs il connaît. Les trackers ajoutés
 * restent sur ce PC : ni le torrent publié ni la fiche ne changent.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { el, errorMessage, icon, setLoading, toast } from './ui.js';

/** Panneau autonome : il charge la liste et se redessine tout seul. */
export function trackersPanel(id) {
    const list = el('ul', { class: 'tracker-list' });
    const input = el('textarea', {
        class: 'input tracker-add__input', rows: '2', spellcheck: 'false', autocomplete: 'off',
        placeholder: 'udp://tracker.example.org:1337/announce', 'aria-label': t('trk.addHint'),
    });
    const add = el('button', { class: 'btn btn--primary btn--sm', type: 'button', text: t('trk.add') });
    const check = el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('trk.check') });
    const error = el('p', { class: 'download__error', hidden: true });
    const root = el('div', { class: 'trackers' },
        el('p', { class: 'setting__help', text: t('trk.help') }),
        list,
        el('div', { class: 'tracker-add' }, input, el('div', { class: 'row' }, add, check)),
        error);

    const showError = (err) => {
        error.hidden = !err;
        error.textContent = err ? errorMessage(err) : '';
    };

    function draw(trackers) {
        if (!trackers.length) {
            list.replaceChildren(el('li', { class: 'muted', text: t('trk.none') }));
            return;
        }
        list.replaceChildren(...trackers.map((tr) => {
            let state = '';
            if (tr.error) state = tr.error;
            else if (tr.seeders != null) state = t('trk.state', { seeders: tr.seeders, leechers: tr.leechers ?? 0 });
            return el('li', { class: 'tracker' },
                el('span', { class: 'tracker__url', text: tr.url, title: tr.url }),
                tr.personal && el('span', { class: 'badge tracker__mine', text: t('trk.mine') }),
                state && el('span', { class: `tracker__state${tr.error ? ' tracker__state--error' : ''}`, text: state }),
                tr.personal && el('button', {
                    class: 'icon-btn tracker__remove', type: 'button', title: t('trk.remove'), 'aria-label': t('trk.remove'),
                    onclick: async (event) => {
                        setLoading(event.currentTarget, true);
                        try {
                            draw(await api.torrentTrackersRemove(id, tr.url));
                            showError(null);
                            toast(t('trk.removed'));
                        } catch (err) {
                            showError(err);
                        }
                    },
                }, icon('trash', 'icon--sm')));
        }));
    }

    add.addEventListener('click', async () => {
        if (!input.value.trim()) return;
        setLoading(add, true);
        try {
            draw(await api.torrentTrackersAdd(id, input.value));
            input.value = '';
            showError(null);
            toast(t('trk.added'));
        } catch (err) {
            showError(err);
        } finally {
            setLoading(add, false);
        }
    });
    check.addEventListener('click', async () => {
        setLoading(check, true);
        try {
            draw(await api.torrentTrackersCheck(id));
            showError(null);
        } catch (err) {
            showError(err);
        } finally {
            setLoading(check, false);
        }
    });

    api.torrentTrackers(id).then(draw).catch(showError);
    return root;
}

/** Fenêtre « Trackers » d'un partage (Mes partages). */
export function openTrackersDialog(id, title) {
    const dialog = el('dialog', { class: 'modal', 'aria-label': t('trk.title') },
        el('div', { class: 'modal__head' },
            el('h2', { class: 'modal__title', text: title ? `${t('trk.title')} · ${title}` : t('trk.title') }),
            el('button', {
                class: 'icon-btn', type: 'button', title: t('trk.close'), 'aria-label': t('trk.close'),
                onclick: () => dialog.close(),
            }, icon('close'))),
        el('div', { class: 'modal__body' }, trackersPanel(id)));
    dialog.addEventListener('close', () => dialog.remove());
    dialog.addEventListener('click', (event) => { if (event.target === dialog) dialog.close(); });
    document.body.append(dialog);
    dialog.showModal();
}

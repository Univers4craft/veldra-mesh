/**
 * Réglages › Catalogue : partageurs masqués (« Masquer tout de ce
 * partageur » sur une fiche). Ne plus masquer laisse leurs fiches revenir
 * aux relevés suivants.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { el, errorMessage, formatDate, toast } from './ui.js';

export function bindMaskedPublishers(container) {
    async function refresh() {
        let list;
        try {
            list = await api.catalogueMasked();
        } catch {
            return; // service indisponible : la liste reste telle quelle
        }
        container.replaceChildren(list.length === 0
            ? el('p', { class: 'field__help', text: t('set.maskedNone') })
            : el('ul', { class: 'masked-list' }, list.map((m) => el('li', { class: 'masked-list__item' },
                el('span', { class: 'masked-list__name', text: `${m.publisher_name} · ${m.publisher_fingerprint}` }),
                el('span', { class: 'field__help', text: t('set.maskedSince', { date: formatDate(m.at) }) }),
                el('button', {
                    class: 'btn btn--ghost btn--sm', type: 'button', text: t('set.unmask'),
                    onclick: async (event) => {
                        event.currentTarget.disabled = true;
                        try {
                            await api.catalogueUnmask(m.publisher);
                            toast(t('set.unmasked', { name: m.publisher_name }));
                            document.dispatchEvent(new Event('catalogue:changed'));
                        } catch (err) {
                            toast(errorMessage(err), 'error');
                        }
                        refresh();
                    },
                })))));
    }
    return { refresh };
}

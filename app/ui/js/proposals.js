/**
 * Proposed sources (Settings > Sources): those of the other users of
 * Veldra Mesh, then free Archive.org collections chosen from what
 * the catalogue lacks. The service receives and checks them; here, we display them and
 * add them in one click, never on their own.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { el, errorMessage, icon, toast } from './ui.js';

export function initProposals(section, add) {
    const list = section.querySelector('[data-proposal-list]');
    const empty = section.querySelector('[data-proposal-empty]');

    async function refresh() {
        let items = [];
        try {
            items = await api.catalogueProposals();
        } catch {
            // Service absent: the list stays empty.
        }
        list.replaceChildren(...items.map(row));
        empty.hidden = items.length > 0;
    }

    function row(p) {
        const kind = t(p.kind === 'rss' ? 'set.kindRss' : 'set.kindArchive');
        const by = p.by.length > 3 ? `${p.by.slice(0, 3).join(', ')}…` : p.by.join(', ');
        const who = p.by.length ? t('set.proposedBy', { names: by, n: p.by.length }) : t('set.suggested');
        const meta = [kind, t(`category.${p.category}`), who, p.adult && t('set.adultTag')].filter(Boolean).join(' · ');
        const button = el('button', { class: 'btn btn--ghost btn--sm', type: 'button' },
            icon('plus', 'icon--sm'), el('span', { text: t('set.addSource') }));
        button.addEventListener('click', async () => {
            button.disabled = true;
            try {
                await add(p);
            } catch (err) {
                toast(errorMessage(err), 'error');
            }
            refresh();
        });
        return el('li', { class: 'source' },
            el('span', { class: 'source__name', text: p.name }),
            el('span', { class: 'source__meta', text: `${meta} — ${p.value}` }),
            el('span', { class: 'source__actions' }, button));
    }

    return { refresh };
}

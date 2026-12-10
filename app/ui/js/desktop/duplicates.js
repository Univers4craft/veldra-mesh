/**
 * "Duplicates" app: what the user has several times among their
 * downloads and shares (same movie, same episode), and the space
 * they would gain by keeping only one version. Nothing is deleted from here:
 * you open the folder or the downloads list to choose.
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, errorMessage, formatBytes, icon, toast } from '../ui.js';

export function buildDuplicates(body) {
    const out = el('div', { class: 'dups' });

    function item(i, biggest) {
        return el('li', { class: 'dups__item' },
            el('span', { class: `badge${i.kind === 'partage' ? ' badge--muted' : ''}`, text: t(`dups.kind.${i.kind}`) }),
            el('span', { class: 'dups__name', text: i.name, title: i.name }),
            el('span', { class: 'widget__meta', text: formatBytes(i.size_bytes) + (biggest ? ` · ${t('dups.biggest')}` : '') }),
            el('span', { class: 'dups__actions' },
                i.folder && el('button', {
                    class: 'icon-btn', type: 'button', title: t('dl.openFolder'), 'aria-label': t('dl.openFolder'),
                    onclick: () => api.openFolder(i.folder).catch((e) => toast(errorMessage(e), 'error')),
                }, icon('folder', 'icon--sm')),
                el('a', {
                    class: 'icon-btn', href: i.kind === 'partage' ? '#partages' : '#telechargements',
                    title: t('dups.manage'), 'aria-label': t('dups.manage'),
                }, icon('edit', 'icon--sm'))));
    }

    async function refresh() {
        const groups = await api.duplicates();
        if (!groups.length) {
            out.replaceChildren(el('p', { class: 'widget__hint', text: t('dups.none') }));
            return;
        }
        const total = groups.reduce((s, g) => s + g.reclaimable_bytes, 0);
        out.replaceChildren(
            el('p', { class: 'widget__big', text: t('dups.summary', { n: groups.length, size: formatBytes(total) }) }),
            ...groups.map((g) => el('section', { class: 'dups__group' },
                el('div', { class: 'dups__head' },
                    el('strong', { text: g.title }),
                    el('span', { class: 'widget__meta', text: t('dups.reclaim', { size: formatBytes(g.reclaimable_bytes) }) })),
                el('ul', { class: 'dups__items' }, ...g.items.map((i, n) => item(i, n === 0))))));
    }

    body.append(el('p', { class: 'widget__hint', text: t('dups.help') }), out);
    return refresh;
}

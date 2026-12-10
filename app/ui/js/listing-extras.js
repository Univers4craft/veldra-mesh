/**
 * Ajouts à la fiche du catalogue : « Suivre la série » (appli Suivi de
 * séries) et l'avertissement « Vous l'avez déjà » quand l'utilisateur a déjà
 * ce film ou cet épisode dans ses téléchargements ou ses partages.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { el, errorMessage, formatBytes, icon, toast } from './ui.js';

export function listingExtras(f) {
    const nodes = [];
    if (f.category === 'serie' && f.work?.startsWith('tv:')) {
        const follow = el('button', { class: 'btn btn--ghost btn--sm btn--block', type: 'button' }, icon('tv', 'icon--sm'), t('series.followThis'));
        follow.addEventListener('click', async () => {
            follow.disabled = true;
            try {
                await api.followAdd(f.work, f.title);
                toast(t('series.followed', { title: f.title }));
                follow.replaceChildren(icon('tv', 'icon--sm'), t('series.following'));
            } catch (err) {
                follow.disabled = false;
                toast(errorMessage(err), 'error');
            }
        });
        api.follows().then((data) => {
            if (data.items.some((s) => s.work === f.work)) {
                follow.disabled = true;
                follow.replaceChildren(icon('tv', 'icon--sm'), t('series.following'));
            }
        }).catch(() => {});
        nodes.push(follow);
    }
    const owned = el('div', { class: 'alert alert--warning listing__owned', hidden: true });
    api.duplicatesOf(f.id).then((items) => {
        if (!items.length) return;
        owned.replaceChildren(
            el('strong', { text: t('dups.already') }),
            el('ul', { class: 'listing__owned-list' }, ...items.slice(0, 3).map((i) => el('li', {
                text: `${t(`dups.kind.${i.kind}`)} · ${i.name} (${formatBytes(i.size_bytes)})`,
            }))));
        owned.hidden = false;
    }).catch(() => {});
    nodes.push(owned);
    return nodes;
}

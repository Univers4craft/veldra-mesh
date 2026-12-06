/**
 * Réputation du partageur d'une fiche, calculée sur ce PC (issue #29) :
 * pièges (programme caché dans un film…), douteux (presque tout mort),
 * nouveau (clé vue depuis peu), établi. Rien n'est envoyé à personne.
 */
import { t } from './i18n.js';
import { el } from './ui.js';

/** Bandeau (pièges, douteux) ou badge (nouveau, établi) ; rien sinon. */
export function reputationNote(f) {
    const r = f.reputation;
    if (!r) return null;
    const facts = t('rep.facts', { fiches: r.fiches, dead: r.dead, traps: r.traps });
    switch (r.level) {
    case 'piege':
        return el('div', { class: 'alert alert--danger fiche__reputation', role: 'note' },
            el('strong', { text: t('rep.trap.title', { name: f.publisher_name }) }),
            el('p', { text: t('rep.trap.text') }),
            el('p', { class: 'field__help', text: facts }));
    case 'douteux':
        return el('div', { class: 'alert alert--warning fiche__reputation', role: 'note' },
            el('strong', { text: t('rep.doubt.title', { name: f.publisher_name }) }),
            el('p', { text: t('rep.doubt.text') }),
            el('p', { class: 'field__help', text: facts }));
    case 'nouveau':
        return el('p', { class: 'fiche__reputation' },
            el('span', { class: 'badge badge--muted', text: t('rep.new'), title: t('rep.newHelp') }));
    case 'etabli':
        return el('p', { class: 'fiche__reputation' },
            el('span', { class: 'badge badge--success', text: t('rep.settled'), title: facts }));
    default:
        return null;
    }
}

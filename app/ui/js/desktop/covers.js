/**
 * Petits outils des applis Suivi de séries, Saisons à compléter et Demandes :
 * affiche d'une fiche (chargée après coup) et téléchargement d'une fiche.
 */
import { api } from '../api.js';
import { poster } from '../catalogue-cards.js';
import { t } from '../i18n.js';
import { el, errorMessage, toast } from '../ui.js';

/** Affiche de la fiche `id` (générée tant que l'image n'est pas arrivée). */
export function cover(id, category, title, extraClass = '') {
    const box = el('span', { class: `cover ${extraClass}` }, poster(category, title, null));
    if (id) {
        api.catalogueImage(id)
            .then((r) => { if (r.image_hex) box.replaceChildren(poster(category, title, r.image_hex)); })
            .catch(() => { /* affiche générée gardée */ });
    }
    return box;
}

/** Affiche faite d'une image en hexadécimal (petite affiche TMDB d'une demande). */
export function hexCover(hex, category, title, extraClass = '') {
    return el('span', { class: `cover ${extraClass}` }, poster(category, title, hex ?? null));
}

export function openListing(id) {
    document.dispatchEvent(new CustomEvent('fiche:open', { detail: id }));
}

/** Lance le téléchargement d'une fiche ; vrai si c'est parti. */
export async function downloadListing(id, quiet = false) {
    try {
        const f = await api.catalogueListing(id);
        if (!f.magnet) throw new Error(t('cat.noLink'));
        await api.torrentAdd(f.magnet);
        if (!quiet) toast(t('dl.added', { name: f.title }));
        return true;
    } catch (err) {
        toast(errorMessage(err), 'error');
        return false;
    }
}

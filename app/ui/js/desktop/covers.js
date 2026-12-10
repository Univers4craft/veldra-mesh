/**
 * Small tools of the Series tracking, Seasons to complete and Requests apps:
 * poster of a listing (loaded afterwards) and download of a listing.
 */
import { api } from '../api.js';
import { poster } from '../catalogue-cards.js';
import { t } from '../i18n.js';
import { el, errorMessage, toast } from '../ui.js';

/** Poster of listing `id` (generated until the image has arrived). */
export function cover(id, category, title, extraClass = '') {
    const box = el('span', { class: `cover ${extraClass}` }, poster(category, title, null));
    if (id) {
        api.catalogueImage(id)
            .then((r) => { if (r.image_hex) box.replaceChildren(poster(category, title, r.image_hex)); })
            .catch(() => { /* generated poster kept */ });
    }
    return box;
}

/** Poster made from a hexadecimal image (small TMDB poster of a request). */
export function hexCover(hex, category, title, extraClass = '') {
    return el('span', { class: `cover ${extraClass}` }, poster(category, title, hex ?? null));
}

export function openListing(id) {
    document.dispatchEvent(new CustomEvent('fiche:open', { detail: id }));
}

/** Starts the download of a listing; true if it started. */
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

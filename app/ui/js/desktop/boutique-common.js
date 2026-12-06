/**
 * Outils partagés par les fenêtres de la Boutique : vignettes, adresses des
 * fichiers installés, libellés.
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, prefs } from '../ui.js';

/** Avertissement des Logiciels accepté (une fois pour toutes sur ce PC). */
export const SOFTWARE_OK_KEY = 'boutique.logicielsOk';

export function softwareAccepted() {
    return prefs.get(SOFTWARE_OK_KEY) === '1';
}

const IN_APP = Boolean(window.__TAURI__);
const BASE = navigator.userAgent.includes('Windows') ? 'http://boutique.localhost/' : 'boutique://localhost/';

/** Adresse d'un fond installé, ou d'une capture ; `null` hors de l'application. */
export function fileUrl(id, capture) {
    if (!IN_APP || !/^[0-9a-f]{32}$/.test(id)) return null;
    return capture === undefined ? `${BASE}${id}` : `${BASE}${id}/capture/${capture}`;
}

const previews = new Map();

/** Vignette d'un article, en adresse `data:` (gardée en mémoire). */
export function previewUrl(id) {
    if (!previews.has(id)) {
        previews.set(id, api.boutiquePreview(id)
            .then((r) => (r.preview_hex ? dataUrl(r.preview_hex) : null))
            .catch(() => { previews.delete(id); return null; }));
    }
    return previews.get(id);
}

function dataUrl(hex) {
    const bytes = new Uint8Array(hex.length / 2);
    for (let i = 0; i < bytes.length; i += 1) bytes[i] = parseInt(hex.substr(i * 2, 2), 16);
    const mime = bytes[0] === 0xff ? 'image/jpeg' : bytes[0] === 0x89 ? 'image/png' : 'image/webp';
    let binary = '';
    bytes.forEach((b) => { binary += String.fromCharCode(b); });
    return `data:${mime};base64,${btoa(binary)}`;
}

/** Image de vignette, remplie dès qu'elle arrive. */
export function thumb(item, extra = '') {
    const img = el('img', { class: `boutique-thumb ${extra}`.trim(), alt: '', loading: 'lazy', decoding: 'async' });
    previewUrl(item.id).then((url) => { if (url) img.src = url; else img.classList.add('boutique-thumb--none'); });
    return img;
}

/** Badge de la forme : Image, GIF, Vidéo, Scène, Logiciel. */
export function formBadge(form) {
    return el('span', { class: `boutique-badge boutique-badge--${form}`, text: t(`boutique.form.${form}`) });
}

export function isAnimated(form) {
    return form === 'gif' || form === 'video' || form === 'scene';
}

/** Libellé d'un état d'installation. */
export function stateLabel(item) {
    const soft = item.form === 'logiciel';
    if (item.etat === 'telechargement') return t('boutique.state.downloading');
    if (item.etat === 'erreur') return t('boutique.state.error');
    if (item.revoked !== undefined && item.etat !== 'absent') return t('plugins.state.revoked');
    if (item.etat === 'maj') return t('boutique.state.update');
    if (item.etat === 'installe') return t(soft ? 'boutique.state.downloaded' : 'boutique.state.installed');
    return '';
}

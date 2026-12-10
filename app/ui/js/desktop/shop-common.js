/**
 * Tools shared by the Shop windows: thumbnails, addresses of
 * installed files, labels.
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, prefs } from '../ui.js';

/** Software warning accepted (once and for all on this PC). */
export const SOFTWARE_OK_KEY = 'boutique.logicielsOk';

export function softwareAccepted() {
    return prefs.get(SOFTWARE_OK_KEY) === '1';
}

const IN_APP = Boolean(window.__TAURI__);
const BASE = navigator.userAgent.includes('Windows') ? 'http://boutique.localhost/' : 'boutique://localhost/';

/** Address of an installed background, or of a screenshot; `null` outside the app. */
export function fileUrl(id, capture) {
    if (!IN_APP || !/^[0-9a-f]{32}$/.test(id)) return null;
    return capture === undefined ? `${BASE}${id}` : `${BASE}${id}/capture/${capture}`;
}

const previews = new Map();

/** Thumbnail of an item, as a `data:` address (kept in memory). */
export function previewUrl(id) {
    if (!previews.has(id)) {
        previews.set(id, api.shopPreview(id)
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

/** Thumbnail image, filled in as soon as it arrives. */
export function thumb(item, extra = '') {
    const img = el('img', { class: `shop-thumb ${extra}`.trim(), alt: '', loading: 'lazy', decoding: 'async' });
    previewUrl(item.id).then((url) => { if (url) img.src = url; else img.classList.add('shop-thumb--none'); });
    return img;
}

/** Badge of the form: Image, GIF, Video, Scene, Software. */
export function formBadge(form) {
    return el('span', { class: `shop-badge shop-badge--${form}`, text: t(`shop.form.${form}`) });
}

export function isAnimated(form) {
    return form === 'gif' || form === 'video' || form === 'scene';
}

/** Label of an installation state. */
export function stateLabel(item) {
    const soft = item.form === 'logiciel';
    if (item.etat === 'telechargement') return t('shop.state.downloading');
    if (item.etat === 'erreur') return t('shop.state.error');
    if (item.revoked !== undefined && item.etat !== 'absent') return t('plugins.state.revoked');
    if (item.etat === 'maj') return t('shop.state.update');
    if (item.etat === 'installe') return t(soft ? 'shop.state.downloaded' : 'shop.state.installed');
    return '';
}

/** Petits utilitaires d'affichage partagés par les écrans. */
import { locale, t } from './i18n.js';

export function setText(selector, value, root = document) {
    root.querySelectorAll(selector).forEach((el) => { el.textContent = value; });
}

/**
 * Crée un élément. Le texte passe toujours par `textContent` : les fiches
 * viennent du réseau et ne doivent jamais être interprétées comme du HTML.
 */
export function el(tag, attrs = {}, ...children) {
    const node = document.createElement(tag);
    for (const [key, value] of Object.entries(attrs)) {
        if (value === null || value === undefined || value === false) continue;
        if (key === 'class') node.className = value;
        else if (key === 'text') node.textContent = value;
        else if (key.startsWith('on')) node.addEventListener(key.slice(2), value);
        else if (key === 'dataset') Object.assign(node.dataset, value);
        else node.setAttribute(key, value === true ? '' : value);
    }
    node.append(...children.flat().filter((c) => c !== null && c !== undefined && c !== false));
    return node;
}

const SVG = 'http://www.w3.org/2000/svg';

export function icon(name, extra = '') {
    const svg = document.createElementNS(SVG, 'svg');
    svg.setAttribute('class', `icon ${extra}`.trim());
    svg.setAttribute('aria-hidden', 'true');
    const use = document.createElementNS(SVG, 'use');
    use.setAttribute('href', `#i-${name}`);
    svg.append(use);
    return svg;
}

export function toast(message, kind = 'info') {
    const box = document.querySelector('[data-toasts]');
    const node = el('div', { class: 'toast', dataset: { kind }, text: message });
    box.append(node);
    // Au-dessus des fenêtres ouvertes (<dialog>), qui passent sinon devant :
    // on la remet en tête à chaque message.
    if (box.showPopover) {
        try {
            if (box.matches(':popover-open')) box.hidePopover();
            box.showPopover();
        } catch { /* ancien moteur : position fixe habituelle */ }
    }
    setTimeout(() => {
        node.remove();
        if (!box.childElementCount && box.hidePopover) {
            try { box.hidePopover(); } catch { /* déjà fermée */ }
        }
    }, 4500);
}

export function setLoading(button, loading) {
    button.toggleAttribute('data-loading', loading);
    button.disabled = loading;
}

export function errorMessage(err) {
    return typeof err === 'string' ? err : t('error.unexpected');
}

const number = (n, digits = 0) => n.toLocaleString(locale(), { maximumFractionDigits: digits });

/** 12345678 → « 12,3 M ». */
export function formatCount(n) {
    if (n >= 1e6) return `${number(n / 1e6, 1)} M`;
    if (n >= 1e3) return `${number(n / 1e3, 1)} k`;
    return number(n);
}

/** Octets en unités binaires : 1 536 → « 1,5 Kio ». */
export function formatBytes(bytes) {
    const units = t('unit.bytes').split(',');
    let value = bytes;
    let i = 0;
    while (value >= 1024 && i < units.length - 1) {
        value /= 1024;
        i += 1;
    }
    return `${number(value, i ? 1 : 0)} ${units[i]}`;
}

export const formatSpeed = (bps) => `${formatBytes(bps)}/s`;

/** 3725 → « 1 h 02 min ». */
export function formatDuration(secs) {
    const d = Math.floor(secs / 86400);
    const h = Math.floor((secs % 86400) / 3600);
    const m = Math.floor((secs % 3600) / 60);
    if (d) return t('time.dh', { d, h });
    if (h) return t('time.hm', { h, m: String(m).padStart(2, '0') });
    if (m) return t('time.m', { m });
    return t('time.s', { s: secs });
}

export function formatDate(unixSecs) {
    return new Date(unixSecs * 1000).toLocaleDateString(locale(), { year: 'numeric', month: 'long', day: 'numeric' });
}

export function debounce(fn, delay) {
    let timer;
    return (...args) => {
        clearTimeout(timer);
        timer = setTimeout(() => fn(...args), delay);
    };
}

/** Ferme une fenêtre modale par ses boutons [data-close] ou un clic à côté. */
export function bindDialog(dialog) {
    dialog.querySelectorAll('[data-close]').forEach((b) => b.addEventListener('click', () => dialog.close()));
    dialog.addEventListener('click', (event) => {
        if (event.target === dialog) dialog.close();
    });
}

/** Lit et écrit une préférence d'affichage sans jamais bloquer l'interface. */
export const prefs = {
    get(key) {
        try { return localStorage.getItem(key); } catch { return null; }
    },
    set(key, value) {
        try { localStorage.setItem(key, value); } catch { /* préférence perdue, sans gravité */ }
    },
    /** Préférence enregistrée en JSON ; `fallback` si absente ou illisible. */
    getJson(key, fallback) {
        try { return JSON.parse(this.get(key)) ?? fallback; } catch { return fallback; }
    },
    setJson(key, value) {
        this.set(key, JSON.stringify(value));
    },
};

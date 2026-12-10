/** Small display utilities shared by the screens. */
import { locale, t } from './i18n.js';

export function setText(selector, value, root = document) {
    root.querySelectorAll(selector).forEach((el) => { el.textContent = value; });
}

/**
 * Creates an element. Text always goes through `textContent`: listings
 * come from the network and must never be interpreted as HTML.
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

const TOAST_MS = 4500;
const TOAST_ICONS = { error: 'alert', success: 'check-circle', info: 'info' };
/** Gap between the search bar and the notification, in pixels. */
const TOAST_GAP = 12;
/** Minimum width next to the search; otherwise, just below. */
const TOAST_MIN = 240;

/**
 * Places the notification to the right of the search bar, at the same
 * height; without a bar (login screen), at the top center. CSSOM:
 * the CSP refuses style attributes.
 */
function placeToasts(box) {
    const search = document.querySelector('.topbar .search');
    const r = search?.getBoundingClientRect();
    const s = box.style;
    s.right = 'auto';
    s.bottom = 'auto';
    if (!r || r.width === 0) {
        box.dataset.place = 'top';
        s.top = '';
        s.left = '';
        s.maxWidth = '';
        return;
    }
    const account = document.querySelector('.topbar .account')?.getBoundingClientRect();
    const limit = account && account.width > 0 ? account.left : window.innerWidth;
    const room = limit - r.right - 2 * TOAST_GAP;
    box.dataset.place = 'search';
    if (room >= TOAST_MIN) {
        s.top = `${r.top}px`;
        s.left = `${r.right + TOAST_GAP}px`;
        s.maxWidth = `${room}px`;
    } else {
        s.top = `${r.bottom + 8}px`;
        s.left = `${r.left}px`;
        s.maxWidth = `${Math.max(r.width, TOAST_MIN)}px`;
    }
}

/**
 * Brief notification, next to the search bar. Only one at a
 * time: the most recent replaces the previous one, and an identical message
 * ("service busy" repeated by several calls) extends the one that is
 * displayed instead of stacking.
 */
export function toast(message, kind = 'info') {
    const box = document.querySelector('[data-toasts]');
    if (!box) return;
    const text = String(message ?? '');
    let node = [...box.children].find((n) => n.dataset.kind === kind && n.dataset.text === text);
    if (!node) {
        node = el('div', {
            class: 'toast', role: kind === 'error' ? 'alert' : 'status', title: text,
            dataset: { kind, text },
        }, icon(TOAST_ICONS[kind] ?? 'info', 'icon--sm toast__icon'), el('span', { class: 'toast__text', text }));
        box.replaceChildren(node);
    }
    placeToasts(box);
    // Above the open windows (<dialog>), which would otherwise be in front:
    // it is put back on top at every message.
    if (box.showPopover) {
        try {
            if (box.matches(':popover-open')) box.hidePopover();
            box.showPopover();
        } catch { /* old engine: usual fixed position */ }
    }
    clearTimeout(node.toastTimer);
    node.toastTimer = setTimeout(() => {
        node.classList.add('is-leaving');
        setTimeout(() => {
            node.remove();
            if (!box.childElementCount && box.hidePopover) {
                try { box.hidePopover(); } catch { /* already closed */ }
            }
        }, 180);
    }, TOAST_MS);
}

export function setLoading(button, loading) {
    button.toggleAttribute('data-loading', loading);
    button.disabled = loading;
}

export function errorMessage(err) {
    return typeof err === 'string' ? err : t('error.unexpected');
}

const number = (n, digits = 0) => n.toLocaleString(locale(), { maximumFractionDigits: digits });

/** 12345678 → "12.3 M". */
export function formatCount(n) {
    if (n >= 1e6) return `${number(n / 1e6, 1)} M`;
    if (n >= 1e3) return `${number(n / 1e3, 1)} k`;
    return number(n);
}

/** Bytes in binary units: 1,536 → "1.5 KiB". */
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

/** 3725 → "1 h 02 min". */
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

/** Closes a modal window through its [data-close] buttons or a click outside. */
export function bindDialog(dialog) {
    dialog.querySelectorAll('[data-close]').forEach((b) => b.addEventListener('click', () => dialog.close()));
    dialog.addEventListener('click', (event) => {
        if (event.target === dialog) dialog.close();
    });
}

/** Reads and writes a display preference without ever blocking the interface. */
export const prefs = {
    get(key) {
        try { return localStorage.getItem(key); } catch { return null; }
    },
    set(key, value) {
        try { localStorage.setItem(key, value); } catch { /* preference lost, no harm done */ }
    },
    remove(key) {
        try { localStorage.removeItem(key); } catch { /* same */ }
    },
    /** Preference saved as JSON; `fallback` if absent or unreadable. */
    getJson(key, fallback) {
        try { return JSON.parse(this.get(key)) ?? fallback; } catch { return fallback; }
    },
    setJson(key, value) {
        this.set(key, JSON.stringify(value));
    },
};

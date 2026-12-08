/**
 * « À voir plus tard » : un signet sur chaque fiche (carte du catalogue et
 * fiche ouverte). La liste reste sur ce PC (et dans la sauvegarde du
 * profil), jamais envoyée aux pairs. Le catalogue la montre comme un onglet,
 * et la barre latérale y mène avec le nombre de fiches gardées.
 */
import { t } from './i18n.js';
import { el, icon, prefs, toast } from './ui.js';

const KEY = 'veldra.plusTard';
const MAX = 500;

const read = () => {
    const list = prefs.getJson(KEY, []);
    return Array.isArray(list) ? list.filter((e) => typeof e?.id === 'string') : [];
};

export const laterIds = () => read().map((e) => e.id);
export const isLater = (id) => read().some((e) => e.id === id);

function write(list) {
    prefs.setJson(KEY, list.slice(0, MAX));
    showBadge();
    document.dispatchEvent(new CustomEvent('later:changed'));
}

export function toggleLater(item) {
    const list = read();
    const at = list.findIndex((e) => e.id === item.id);
    if (at >= 0) {
        list.splice(at, 1);
        write(list);
        return false;
    }
    if (list.length >= MAX) {
        toast(t('later.full', { n: MAX }), 'error');
        return false;
    }
    write([{ id: item.id, title: item.title ?? '', at: Date.now() }, ...list]);
    return true;
}

function paint(node, on) {
    node.classList.toggle('is-on', on);
    const label = on ? t('later.remove') : t('later.add');
    node.title = label;
    node.setAttribute('aria-label', label);
    node.setAttribute('aria-pressed', String(on));
}

/**
 * Signet posé sur une carte. La carte est elle-même un bouton : le signet
 * est un `span` au rôle de bouton, qui garde son clic pour lui.
 */
export function laterMark(item) {
    const mark = el('span', { class: 'later-mark', role: 'button', tabindex: '0' }, icon('bookmark', 'icon--sm'));
    paint(mark, isLater(item.id));
    const act = (event) => {
        event.preventDefault();
        event.stopPropagation();
        paint(mark, toggleLater(item));
    };
    mark.addEventListener('click', act);
    mark.addEventListener('keydown', (event) => {
        if (event.key === 'Enter' || event.key === ' ') act(event);
    });
    return mark;
}

/** Bouton « À voir plus tard » de la fiche ouverte. */
export function laterButton(item) {
    const text = el('span');
    const button = el('button', { class: 'btn btn--ghost later-button', type: 'button' }, icon('bookmark', 'icon--sm'), text);
    const show = (on) => {
        button.classList.toggle('is-on', on);
        button.setAttribute('aria-pressed', String(on));
        text.textContent = on ? t('later.saved') : t('later.add');
    };
    show(isLater(item.id));
    button.addEventListener('click', () => show(toggleLater(item)));
    return button;
}

/** Pastille de la barre latérale, et le lien qui ouvre l'onglet. */
function showBadge() {
    const badge = document.querySelector('[data-later-badge]');
    if (!badge) return;
    const n = read().length;
    badge.hidden = n === 0;
    badge.textContent = String(n);
}

export function initLater() {
    showBadge();
    document.querySelector('[data-later-link]')?.addEventListener('click', () => {
        // Après le changement de vue, pour que le catalogue soit prêt.
        setTimeout(() => document.dispatchEvent(new CustomEvent('catalogue:later')));
    });
}

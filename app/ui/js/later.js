/**
 * "Watch later": a bookmark on each listing (catalogue card and
 * open listing). The list stays on this PC (and in the profile
 * backup), never sent to peers. The catalogue shows it as a tab,
 * and the sidebar leads there with the number of kept listings.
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
 * Bookmark placed on a card. The card is itself a button: the bookmark
 * is a `span` with a button role, which keeps its click for itself.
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

/** "Watch later" button of the open listing. */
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

/** Sidebar badge, and the link that opens the tab. */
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
        // After the view change, so that the catalogue is ready.
        setTimeout(() => document.dispatchEvent(new CustomEvent('catalogue:later')));
    });
}

/**
 * Small floating menu opened under a button: a person's card in
 * the chat (click on their username) and the "⋯" menu of private messages.
 * Only one at a time; Esc or a click elsewhere closes it.
 */
import { avatarLetter, fingerprint } from './talk.js';
import { t } from './i18n.js';
import { el, icon } from './ui.js';

let current = null;

export function closeMenu() {
    if (!current) return;
    current.box.remove();
    current.anchor.setAttribute('aria-expanded', 'false');
    document.removeEventListener('pointerdown', onOutside, true);
    document.removeEventListener('keydown', onKey, true);
    current = null;
}

function onOutside(event) {
    if (current && !current.box.contains(event.target) && !current.anchor.contains(event.target)) closeMenu();
}
function onKey(event) {
    if (event.key === 'Escape') {
        const anchor = current?.anchor;
        closeMenu();
        anchor?.focus();
    }
}

/** Opens `content` under `anchor` (a second click on the same button closes it). */
export function openMenu(anchor, content, { align = 'start' } = {}) {
    if (current?.anchor === anchor) {
        closeMenu();
        return;
    }
    closeMenu();
    const box = el('div', { class: 'pmenu', role: 'menu' }, content);
    // In a modal window, the menu must be inside the window to appear in front.
    (anchor.closest('dialog[open]') ?? document.body).append(box);
    const rect = anchor.getBoundingClientRect();
    const width = box.offsetWidth;
    const left = align === 'end' ? rect.right - width : rect.left;
    box.style.left = `${Math.max(8, Math.min(left, innerWidth - width - 8))}px`;
    const below = rect.bottom + 6;
    box.style.top = `${below + box.offsetHeight > innerHeight - 8 ? rect.top - box.offsetHeight - 6 : below}px`;
    anchor.setAttribute('aria-expanded', 'true');
    current = { box, anchor };
    document.addEventListener('pointerdown', onOutside, true);
    document.addEventListener('keydown', onKey, true);
    box.querySelector('button')?.focus({ preventScroll: true });
}

/** A menu row. `danger` colors it red (Block). */
export function menuItem(name, label, onClick, { danger = false } = {}) {
    return el('button', {
        class: `pmenu__item${danger ? ' pmenu__item--danger' : ''}`, type: 'button', role: 'menuitem',
        onclick: () => { closeMenu(); onClick(); },
    }, icon(name, 'icon--sm'), el('span', { text: label }));
}

/** Header of a person's card: avatar, username·fingerprint, online or not. */
export function personHeader(person) {
    return el('div', { class: 'pmenu__head' },
        el('span', { class: 'avatar', 'aria-hidden': 'true', text: avatarLetter(person.pseudo) }),
        el('div', { class: 'pmenu__who' },
            el('strong', {}, person.pseudo, el('span', { class: 'msg__fp', text: `·${fingerprint(person.user)}` })),
            el('span', { class: 'muted pmenu__status', text: person.online ? t('dm.online') : t('dm.offline') })));
}

export const menuSeparator = () => el('hr', { class: 'pmenu__sep' });

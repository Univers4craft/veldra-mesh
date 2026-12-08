/**
 * Petit menu flottant ouvert sous un bouton : la carte d'une personne dans
 * le chat (clic sur son pseudo) et le menu « ⋯ » des messages privés.
 * Un seul à la fois ; Échap ou un clic ailleurs le ferme.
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

/** Ouvre `content` sous `anchor` (un second clic sur le même bouton le ferme). */
export function openMenu(anchor, content, { align = 'start' } = {}) {
    if (current?.anchor === anchor) {
        closeMenu();
        return;
    }
    closeMenu();
    const box = el('div', { class: 'pmenu', role: 'menu' }, content);
    // Dans une fenêtre modale, le menu doit être dans la fenêtre pour passer devant.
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

/** Une ligne du menu. `danger` la colore en rouge (Bloquer). */
export function menuItem(name, label, onClick, { danger = false } = {}) {
    return el('button', {
        class: `pmenu__item${danger ? ' pmenu__item--danger' : ''}`, type: 'button', role: 'menuitem',
        onclick: () => { closeMenu(); onClick(); },
    }, icon(name, 'icon--sm'), el('span', { text: label }));
}

/** En-tête de la carte d'une personne : avatar, pseudo·empreinte, en ligne ou non. */
export function personHeader(person) {
    return el('div', { class: 'pmenu__head' },
        el('span', { class: 'avatar', 'aria-hidden': 'true', text: avatarLetter(person.pseudo) }),
        el('div', { class: 'pmenu__who' },
            el('strong', {}, person.pseudo, el('span', { class: 'msg__fp', text: `·${fingerprint(person.user)}` })),
            el('span', { class: 'muted pmenu__status', text: person.online ? t('dm.online') : t('dm.offline') })));
}

export const menuSeparator = () => el('hr', { class: 'pmenu__sep' });

/**
 * Building blocks shared by the Customize and Desktop Settings windows: panes
 * with navigation on the left, groups, setting cards, switches,
 * segmented choices and checkbox lists.
 */
import { el, icon } from '../ui.js';

/**
 * Fills `body` with panes. `panes`: [{ id, icon, label, build }], where
 * `build()` returns the pane content. Returns `redraw()`, which rebuilds
 * the displayed pane.
 */
export function createPanes(body, panes, label) {
    let current = panes[0].id;
    const nav = el('nav', { class: 'os-prefs__nav', 'aria-label': label });
    const pane = el('div', { class: 'os-prefs__pane' });
    body.classList.add('os-win__body--flush');
    body.append(el('div', { class: 'os-prefs' }, nav, pane));

    function redraw() {
        nav.replaceChildren(...panes.map((p) => el('button', {
            class: 'os-prefs__tab', type: 'button', 'aria-current': p.id === current ? 'page' : null,
            onclick: () => { current = p.id; pane.scrollTop = 0; redraw(); },
        }, icon(p.icon, 'icon--sm'), el('span', { text: p.label }))));
        const def = panes.find((p) => p.id === current);
        pane.replaceChildren(el('h2', { class: 'os-prefs__title', text: def.label }), ...def.build());
    }
    redraw();
    return redraw;
}

export function group(title, ...children) {
    return el('section', { class: 'os-group' }, el('h3', { class: 'os-group__title', text: title }), ...children);
}

export function card(...rows) {
    return el('div', { class: 'os-card' }, ...rows);
}

export function hint(text) {
    return el('p', { class: 'os-hint', text });
}

/** Label of a row, with an optional explanation below. */
export function rowText(label, help) {
    return el('span', { class: 'os-row__text' },
        el('span', { class: 'os-row__label', text: label }),
        help ? el('span', { class: 'os-row__hint', text: help }) : null);
}

export function row(label, control, help) {
    return el('div', { class: 'os-row' }, rowText(label, help), control);
}

export function switchRow(label, on, set, help) {
    const box = el('input', { type: 'checkbox', role: 'switch' });
    box.checked = on;
    box.addEventListener('change', () => set(box.checked));
    return el('label', { class: 'switch os-row' }, rowText(label, help), box);
}

/** Exclusive choice. `options`: [[value, label]]. */
export function segment(options, current, set, label) {
    return el('div', { class: 'os-segment', role: 'group', 'aria-label': label },
        ...options.map(([value, text]) => el('button', {
            class: 'os-segment__btn', type: 'button', 'aria-pressed': String(value === current), text,
            onclick: () => { if (value !== current) set(value); },
        })));
}

/** Checkboxes. `items`: [[id, label]]; `set(id, checked)`. */
export function checks(items, isOn, set) {
    return el('div', { class: 'os-checks' }, ...items.map(([id, label]) => {
        const box = el('input', { type: 'checkbox' });
        box.checked = isOn(id);
        box.addEventListener('change', () => set(id, box.checked));
        return el('label', { class: 'os-check' }, box, el('span', { text: label }));
    }));
}

/** `list` with or without `id`, without duplicates. */
export function toggleIn(list, id, on) {
    const rest = list.filter((x) => x !== id);
    return on ? [...rest, id] : rest;
}

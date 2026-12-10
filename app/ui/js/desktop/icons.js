/**
 * Desktop icons: placement on a grid (adjustable spacing and arrangement
 * direction), drag and drop, selection, opening on single
 * or double click, automatic arrangement that keeps the chosen order.
 */
import { t } from '../i18n.js';
import { el, icon } from '../ui.js';

const CELL = { sm: 84, md: 100, lg: 124 };
const GAP = { tight: -6, normal: 0, wide: 24 };
const DRAG_START = 6;

/**
 * `apps()`: apps to show, in order; `state`: desktop state
 * (icons, iconSize, grid, arrangeFlow, autoArrange, openWith).
 */
export function createIcons(layer, { state, apps, save, launch }) {
    let selected = null;

    const size = () => CELL[state.iconSize] ?? CELL.md;
    const pitch = () => size() + (GAP[state.grid] ?? 0);
    const rows = () => Math.max(1, Math.floor(layer.clientHeight / pitch()));
    const cols = () => Math.max(1, Math.floor(layer.clientWidth / pitch()));
    const byRows = () => state.arrangeFlow === 'rows';

    /** Cell of rank `i` in the chosen arrangement direction. */
    function slot(i) {
        if (byRows()) return [i % cols(), Math.floor(i / cols())];
        return [Math.floor(i / rows()), i % rows()];
    }

    function rank(cell) {
        return byRows() ? cell[1] * cols() + cell[0] : cell[0] * rows() + cell[1];
    }

    function fits(cell) {
        return byRows() ? cell[0] < cols() : cell[1] < rows();
    }

    function freeCell(taken, start) {
        for (let i = start; ; i += 1) {
            const cell = slot(i);
            if (!taken.has(key(cell))) return cell;
        }
    }

    /** Tightens the icons without changing their order; `first` goes first on a tie. */
    function pack(first) {
        const list = apps().map((a, i) => ({ id: a.id, i, r: state.icons[a.id] ? rank(state.icons[a.id]) : Infinity }));
        list.sort((a, b) => a.r - b.r || (a.id === first ? -1 : 0) || (b.id === first ? 1 : 0) || a.i - b.i);
        state.icons = Object.fromEntries(list.map((item, i) => [item.id, slot(i)]));
    }

    function render() {
        layer.style.setProperty('--cell', `${size()}px`);
        if (state.autoArrange) pack(null);
        const taken = new Set();
        layer.replaceChildren(...apps().map((def, index) => {
            let cell = state.icons[def.id];
            if (!cell || !fits(cell) || taken.has(key(cell))) cell = freeCell(taken, index);
            taken.add(key(cell));
            return tile(def, cell);
        }));
    }

    function drop(id, from, event) {
        const p = pitch();
        const box = layer.getBoundingClientRect();
        const col = Math.max(0, Math.min(Math.floor((event.clientX - box.left) / p), cols() - 1));
        const row = Math.max(0, Math.min(Math.floor((event.clientY - box.top) / p), rows() - 1));
        if (state.autoArrange) {
            state.icons[id] = [col, row];
            pack(id);
        } else {
            const other = Object.entries(state.icons).find(([o, c]) => o !== id && c[0] === col && c[1] === row);
            if (other) state.icons[other[0]] = from;
            state.icons[id] = [col, row];
        }
        save();
        render();
    }

    function tile(def, cell) {
        const p = pitch();
        const double = state.openWith !== 'single';
        const node = el('button', {
            class: `os-icon${selected === def.id ? ' os-icon--selected' : ''}`, type: 'button', dataset: { app: def.id },
            title: t(double ? 'home.openHint' : 'home.openHintSingle'),
            ondblclick: double ? () => launch(def.id) : null,
            onkeydown: (e) => { if (e.key === 'Enter') launch(def.id); },
        }, el('span', { class: 'os-icon__tile', dataset: { app: def.id } }, icon(def.icon)), el('span', { class: 'os-icon__label', text: t(`home.w.${def.id}`) }));
        node.style.setProperty('--icon-x', `${cell[0] * p}px`);
        node.style.setProperty('--icon-y', `${cell[1] * p}px`);
        node.addEventListener('pointerdown', (event) => {
            if (event.button !== 0) return;
            select(def.id);
            const from = { x: event.clientX, y: event.clientY };
            let moved = false;
            node.setPointerCapture(event.pointerId);
            const move = (e) => {
                const dx = e.clientX - from.x;
                const dy = e.clientY - from.y;
                if (!moved && Math.hypot(dx, dy) < DRAG_START) return;
                moved = true;
                node.classList.add('os-icon--dragging');
                node.style.setProperty('--drag-x', `${dx}px`);
                node.style.setProperty('--drag-y', `${dy}px`);
            };
            const up = (e) => {
                node.removeEventListener('pointermove', move);
                node.removeEventListener('pointerup', up);
                if (moved) drop(def.id, cell, e);
                else if (!double) launch(def.id);
            };
            node.addEventListener('pointermove', move);
            node.addEventListener('pointerup', up);
        });
        return node;
    }

    function select(id) {
        selected = id;
        layer.querySelectorAll('.os-icon').forEach((n) => n.classList.toggle('os-icon--selected', n.dataset.app === id));
    }

    return {
        render,
        select,
        /** Arranges the icons in the order of the apps. */
        arrange() {
            state.icons = Object.fromEntries(apps().map((a, i) => [a.id, slot(i)]));
            save();
            render();
        },
    };
}

function key(cell) {
    return `${cell[0]}:${cell[1]}`;
}

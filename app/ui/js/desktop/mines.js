/**
 * Desktop minesweeper: three levels, first click always safe, flags on
 * right click (or long press), timer and best times kept on this PC.
 */
import { t } from '../i18n.js';
import { el, prefs } from '../ui.js';

const LEVELS = {
    facile: { cols: 9, rows: 9, mines: 10 },
    moyen: { cols: 16, rows: 16, mines: 40 },
    difficile: { cols: 24, rows: 16, mines: 75 },
};
const BEST_KEY = 'home.mines.best';
const LONG_PRESS = 450;

export function buildMines(body) {
    let level = 'facile';
    let game = null;
    let ticker = null;
    const root = el('div', { class: 'mines' });
    body.append(root);

    function newGame() {
        const { cols, rows, mines } = LEVELS[level];
        game = { cols, rows, mines, cells: Array.from({ length: cols * rows }, () => ({ mine: false, open: false, flag: false, near: 0 })), started: 0, ended: 0, state: 'pret', flags: 0 };
        clearInterval(ticker);
        draw();
    }

    function neighbours(i) {
        const x = i % game.cols;
        const y = Math.floor(i / game.cols);
        const list = [];
        for (let dy = -1; dy <= 1; dy += 1) {
            for (let dx = -1; dx <= 1; dx += 1) {
                const nx = x + dx;
                const ny = y + dy;
                if ((dx || dy) && nx >= 0 && ny >= 0 && nx < game.cols && ny < game.rows) list.push(ny * game.cols + nx);
            }
        }
        return list;
    }

    /** Mines placed at the first click, never on the cell or around it. */
    function plant(safe) {
        const forbidden = new Set([safe, ...neighbours(safe)]);
        const spots = game.cells.map((_, i) => i).filter((i) => !forbidden.has(i));
        for (let n = 0; n < game.mines && spots.length; n += 1) {
            const pick = spots.splice(Math.floor(Math.random() * spots.length), 1)[0];
            game.cells[pick].mine = true;
        }
        game.cells.forEach((c, i) => { c.near = neighbours(i).filter((j) => game.cells[j].mine).length; });
        game.started = Date.now();
        game.state = 'jeu';
        ticker = setInterval(() => {
            if (!body.isConnected) clearInterval(ticker);
            else root.querySelector('[data-mines-time]').textContent = seconds();
        }, 500);
    }

    function open(i) {
        if (game.state === 'pret') plant(i);
        const cell = game.cells[i];
        if (game.state !== 'jeu' || cell.open || cell.flag) return;
        if (cell.mine) {
            cell.open = true;
            finish('perdu');
            return;
        }
        const stack = [i];
        while (stack.length) {
            const c = game.cells[stack.pop()];
            if (c.open || c.flag) continue;
            c.open = true;
            if (c.near === 0) stack.push(...neighbours(game.cells.indexOf(c)));
        }
        if (game.cells.every((c) => c.mine || c.open)) finish('gagne');
    }

    function flag(i) {
        const cell = game.cells[i];
        if (game.state !== 'jeu' || cell.open) return;
        cell.flag = !cell.flag;
        game.flags += cell.flag ? 1 : -1;
    }

    function finish(state) {
        game.state = state;
        game.ended = Date.now();
        clearInterval(ticker);
        game.cells.forEach((c) => { if (c.mine) c.open = c.open || state === 'perdu'; });
        if (state === 'gagne') {
            const best = prefs.getJson(BEST_KEY, {});
            const time = Math.round((game.ended - game.started) / 1000);
            if (!best[level] || time < best[level]) prefs.setJson(BEST_KEY, { ...best, [level]: time });
        }
    }

    const seconds = () => String(game.started ? Math.round(((game.ended || Date.now()) - game.started) / 1000) : 0);

    function cellButton(cell, i) {
        let label = '';
        if (cell.open) label = cell.mine ? '💣' : cell.near ? String(cell.near) : '';
        else if (cell.flag) label = '🚩';
        const button = el('button', {
            class: `mines__cell${cell.open ? ' mines__cell--open' : ''}${cell.open && cell.mine ? ' mines__cell--boom' : ''}`,
            type: 'button', text: label, dataset: cell.open && cell.near && !cell.mine ? { near: String(cell.near) } : {},
            'aria-label': cell.open ? (cell.mine ? t('mines.mine') : String(cell.near)) : t('mines.hidden'),
        });
        let pressTimer = null;
        let longPressed = false;
        button.addEventListener('pointerdown', () => {
            longPressed = false;
            pressTimer = setTimeout(() => { longPressed = true; flag(i); draw(); }, LONG_PRESS);
        });
        button.addEventListener('pointerup', () => clearTimeout(pressTimer));
        button.addEventListener('pointerleave', () => clearTimeout(pressTimer));
        button.addEventListener('click', () => {
            if (longPressed) return;
            open(i);
            draw();
        });
        button.addEventListener('contextmenu', (e) => {
            e.preventDefault();
            e.stopPropagation();
            flag(i);
            draw();
        });
        return button;
    }

    function draw() {
        const best = prefs.getJson(BEST_KEY, {})[level];
        const status = { pret: t('mines.ready'), jeu: '🙂', perdu: t('mines.lost'), gagne: t('mines.won') }[game.state];
        const board = el('div', { class: 'mines__board' }, ...game.cells.map(cellButton));
        board.style.setProperty('--cols', String(game.cols));
        root.replaceChildren(
            el('div', { class: 'mines__bar' },
                el('select', { class: 'input select mines__level', 'aria-label': t('mines.level'), onchange: (e) => { level = e.target.value; newGame(); } },
                    ...Object.keys(LEVELS).map((l) => el('option', { value: l, selected: l === level, text: t(`mines.${l}`) }))),
                el('span', { class: 'mines__count', text: `💣 ${game.mines - game.flags}` }),
                el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: status, onclick: newGame }),
                el('span', { class: 'mines__count' }, '⏱ ', el('span', { dataset: { minesTime: '' }, text: seconds() })),
                best ? el('span', { class: 'widget__meta', text: t('mines.best', { n: best }) }) : null),
            board);
    }

    newGame();
    return null;
}

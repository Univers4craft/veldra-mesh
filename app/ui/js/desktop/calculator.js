/**
 * Desktop calculator: on-screen keyboard and physical keyboard, operator
 * precedence and parentheses, session history. The calculation is done
 * by a small parser, never by `eval`.
 */
import { locale, t } from '../i18n.js';
import { el } from '../ui.js';

const KEYS = [
    ['C', '(', ')', '÷'],
    ['7', '8', '9', '×'],
    ['4', '5', '6', '−'],
    ['1', '2', '3', '+'],
    ['±', '0', ',', '='],
];
const KEYBOARD = { '/': '÷', '*': '×', '-': '−', '+': '+', '.': ',', ',': ',', Enter: '=', '=': '=', Escape: 'C', '(': '(', ')': ')', '%': '%' };
const MAX_HISTORY = 20;

export function buildCalculator(body) {
    let expr = '';
    let justEvaluated = false;
    const history = [];
    const screen = el('output', { class: 'calc__screen', 'aria-live': 'polite' });
    const line = el('div', { class: 'calc__expr' });
    const list = el('ol', { class: 'calc__history', 'aria-label': t('calc.history') });

    const show = () => {
        line.textContent = expr || '0';
        const preview = expr ? evaluate(expr) : 0;
        screen.textContent = Number.isFinite(preview) ? format(preview) : '';
    };

    function press(key) {
        if (key === 'C') {
            expr = '';
        } else if (key === '⌫') {
            expr = expr.slice(0, -1);
        } else if (key === '=') {
            const value = evaluate(expr);
            if (!Number.isFinite(value)) {
                screen.textContent = t('calc.error');
                return;
            }
            history.unshift(`${expr} = ${format(value)}`);
            history.length = Math.min(history.length, MAX_HISTORY);
            list.replaceChildren(...history.map((h) => el('li', { text: h })));
            expr = format(value).replace(/\s/g, '');
            justEvaluated = true;
            show();
            return;
        } else if (key === '±') {
            expr = expr.startsWith('−(') && expr.endsWith(')') ? expr.slice(2, -1) : expr ? `−(${expr})` : '−';
        } else {
            // A digit right after "=" starts a new calculation.
            if (justEvaluated && /[0-9,]/.test(key)) expr = '';
            expr += key;
        }
        justEvaluated = false;
        show();
    }

    const pad = el('div', { class: 'calc__pad' }, ...KEYS.flat().map((key) => el('button', {
        class: `calc__key${/[÷×−+=]/.test(key) ? ' calc__key--op' : ''}${key === '=' ? ' calc__key--eq' : ''}`,
        type: 'button', text: key, onclick: () => press(key),
    })));
    const root = el('div', { class: 'calc', tabindex: '0', 'aria-label': t('home.w.calculator') },
        el('div', { class: 'calc__display' }, line, screen), pad, list);
    root.addEventListener('keydown', (e) => {
        const key = /^[0-9]$/.test(e.key) ? e.key : e.key === 'Backspace' ? '⌫' : KEYBOARD[e.key];
        if (!key) return;
        e.preventDefault();
        press(key);
    });
    body.append(root);
    show();
    root.focus();
    return null;
}

function format(n) {
    return Number(n.toPrecision(12)).toLocaleString(locale(), { maximumFractionDigits: 10 });
}

/** Computes "2+3×(4−1)"; NaN if the expression is incomplete. */
export function evaluate(text) {
    const tokens = text.replace(/,/g, '.').match(/\d*\.?\d+|\d+\.|[+−×÷%()]/g) ?? [];
    let i = 0;
    const peek = () => tokens[i];
    const next = () => tokens[i++];

    function factor() {
        const tok = next();
        if (tok === '−') return -factor();
        if (tok === '+') return factor();
        if (tok === '(') {
            const v = sum();
            if (next() !== ')') return Number.NaN;
            return percent(v);
        }
        const v = Number.parseFloat(tok);
        return Number.isFinite(v) ? percent(v) : Number.NaN;
    }
    function percent(v) {
        let value = v;
        while (peek() === '%') {
            next();
            value /= 100;
        }
        return value;
    }
    function product() {
        let v = factor();
        while (peek() === '×' || peek() === '÷') {
            const op = next();
            const r = factor();
            v = op === '×' ? v * r : v / r;
        }
        return v;
    }
    function sum() {
        let v = product();
        while (peek() === '+' || peek() === '−') {
            const op = next();
            const r = product();
            v = op === '+' ? v + r : v - r;
        }
        return v;
    }
    const value = sum();
    return i === tokens.length ? value : Number.NaN;
}
